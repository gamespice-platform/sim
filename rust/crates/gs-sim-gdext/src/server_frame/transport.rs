use super::{Obj, nodes::GSSimServerFrameNode, whole};
use crate::game_frame::obj;
#[cfg(feature = "net_history")]
static DUAL: crate::stock::Stock = crate::stock::Stock::new(
    "gs_transport_dual.gd",
    &[
        "advertised_enet_port",
        "serves_enet",
        "demux",
        "add_datagram_handler",
    ],
);
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn share_udp_port(this: Gd<Self>, port: i64, claim: Callable, handle: Callable) -> bool {
        let Some(mut transport) = obj(&this.upcast(), "_transport") else {
            return false;
        };
        #[cfg(feature = "net_history")]
        if transport.is_class("GSSimTransportNode") && DUAL.own(&transport) & 8 == 0 {
            return crate::gs_core::transport::add(&mut transport, port, claim, handle);
        }
        transport.has_method("add_datagram_handler")
            && transport
                .call("add_datagram_handler", vslice![port, claim, handle])
                .booleanize()
    }
    #[func(gd_self)]
    fn unshare_udp_port(this: Gd<Self>, handle: Callable) {
        let Some(mut transport) = obj(&this.upcast(), "_transport") else {
            return;
        };
        if !transport.has_method("demux") {
            return;
        }
        #[cfg(feature = "net_history")]
        if transport.is_class("GSSimTransportNode") && DUAL.own(&transport) & 4 == 0 {
            if let Some(side) = crate::gs_core::transport::demux(&transport)
                && let Ok(mut demux) = side
                    .get("native")
                    .try_to::<Gd<crate::gs_core::net_demux::GSSimUdpDemux>>()
            {
                demux.bind_mut().remove_handler(handle);
                return;
            }
        }
        if let Ok(mut demux) = transport.call("demux", &[]).try_to::<Obj>() {
            demux.call("remove_handler", vslice![handle]);
        }
    }
    #[func(gd_self)]
    fn enet_port(this: Gd<Self>) -> i64 {
        let server = this.upcast::<Object>();
        let Some(mut transport) = obj(&server, "_transport") else {
            return 0;
        };
        #[cfg(feature = "net_history")]
        if DUAL.own(&transport) & 3 == 0 && DUAL.extends(&transport) {
            return if crate::gs_core::transport::serves(&transport) {
                whole(&transport, "_enet_bound_port")
            } else {
                0
            };
        }
        if transport.has_method("advertised_enet_port") {
            let port = transport
                .call("advertised_enet_port", &[])
                .try_to::<i64>()
                .unwrap_or_default();
            if port > 0 || !transport.is_class("GSSimTransportNode") {
                return port;
            }
        }
        if transport.call("scheme", &[]).stringify().to_string() == "udp" {
            obj(&server, "config").map_or(0, |config| whole(&config, "port"))
        } else {
            0
        }
    }
    #[func(gd_self)]
    fn peer_transport(this: Gd<Self>, peer_id: i64) -> GString {
        let Some(mut peer) = obj(&this.upcast(), "_peer") else {
            return GString::new();
        };
        #[cfg(feature = "net_history")]
        if let Ok(dual) = peer
            .clone()
            .try_cast::<crate::gs_core::net_dual::GSSimDualPeer>()
        {
            return dual.bind().backend_name(peer_id as i32);
        }
        if peer.has_method("backend_name") {
            peer.call("backend_name", vslice![peer_id]).stringify()
        } else {
            GString::new()
        }
    }
    #[func(gd_self)]
    fn _address_of(this: Gd<Self>, peer_id: i64) -> GString {
        let Some(mut peer) = obj(&this.upcast(), "_peer") else {
            return GString::new();
        };
        #[cfg(feature = "net_history")]
        if let Ok(dual) = peer
            .clone()
            .try_cast::<crate::gs_core::net_dual::GSSimDualPeer>()
        {
            let address = dual.bind().get_peer_address(peer_id as i32);
            return if address.is_empty() {
                GString::from("unknown")
            } else {
                address
            };
        }
        if peer.has_method("get_peer_address") {
            let address = peer.call("get_peer_address", vslice![peer_id]);
            if !address.is_nil() && !address.stringify().is_empty() {
                return address.stringify();
            }
        }
        if peer.has_method("get_peer")
            && let Ok(mut packet) = peer.call("get_peer", vslice![peer_id]).try_to::<Obj>()
            && packet.has_method("get_remote_address")
        {
            return packet.call("get_remote_address", &[]).stringify();
        }
        GString::from("unknown")
    }
}

pub(super) fn host(address: &GString) -> GString {
    #[cfg(feature = "net_history")]
    let host = crate::gs_core::transport::address(address, 0)
        .at("host")
        .stringify();
    #[cfg(not(feature = "net_history"))]
    let host = {
        let raw = address.to_string();
        let source = raw.trim();
        let base = source
            .split_once("://")
            .map_or(source, |(_, part)| part)
            .split('/')
            .next()
            .unwrap_or_default();
        if let Some((host, _)) = base.strip_prefix('[').and_then(|text| text.split_once(']')) {
            GString::from(host)
        } else if base.matches(':').count() == 1 {
            GString::from(base.split(':').next().unwrap_or_default())
        } else {
            GString::from(base)
        }
    };
    if host.is_empty() {
        address.clone()
    } else {
        host
    }
}
