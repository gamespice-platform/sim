//! A transport is a Resource, with an optional dual UDP/WebSocket peer at runtime.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::net_demux::GSSimUdpDemux;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::Resource;
use godot::prelude::*;
type Obj = Gd<Object>;

static DUAL: Stock = Stock::new(
    "gs_transport_dual.gd",
    &["demux", "serves_enet", "add_datagram_handler"],
);
static DEMUX: Stock = Stock::new("gs_udp_demux.gd", &["public_port", "add_handler"]);
pub(crate) fn demux(transport: &Obj) -> Option<Obj> {
    obj(transport, "_peer").and_then(|peer| obj(&peer, "demux"))
}
pub(crate) fn serves(transport: &Obj) -> bool {
    obj(transport, "_peer")
        .and_then(|peer| obj(&peer, "enet"))
        .is_some()
}
pub(crate) fn add(transport: &mut Obj, port: i64, claim: Callable, handle: Callable) -> bool {
    let side = if DUAL.own(transport) & 1 != 0 {
        transport.call("demux", &[]).try_to::<Obj>().ok()
    } else {
        demux(transport)
    };
    let Some(mut side) = side else { return false };
    if DEMUX.own(&side) == 0
        && let Ok(mut core) = side.get("native").try_to::<Gd<GSSimUdpDemux>>()
    {
        let mut core = core.bind_mut();
        if i64::from(core.public_port()) != port {
            return false;
        }
        core.add_handler(claim, handle);
        return true;
    }
    if side.call("public_port", &[]).try_to::<i64>().ok() != Some(port) {
        return false;
    }
    side.call("add_handler", vslice![claim, handle]);
    true
}
pub(crate) fn address(raw: &GString, default_port: i64) -> VarDictionary {
    let text = raw.to_string();
    let mut host = text.trim();
    let mut scheme = String::new();
    let mut path = "";
    let mut port = default_port;
    if let Some((prefix, rest)) = host.split_once("://")
        && !prefix.is_empty()
    {
        scheme = prefix.to_lowercase();
        host = rest;
    }
    if let Some(index) = host.find('/') {
        path = &host[index..];
        host = &host[..index];
    }
    if let Some(literal) = host.strip_prefix('[') {
        if let Some((addr, rest)) = literal.split_once(']') {
            host = addr;
            if let Some(value) = rest.strip_prefix(':').and_then(|v| v.parse::<i64>().ok()) {
                port = value;
            }
        }
    } else if host.matches(':').count() == 1
        && let Some((name, value)) = host.split_once(':')
    {
        host = name;
        if let Ok(value) = value.parse::<i64>() {
            port = value;
        }
    }
    vdict! {"scheme"=>scheme,"host"=>host,"port"=>port,"path"=>path}
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimTransportNode {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimTransportNode {
    #[func]
    fn normalise_address(raw: GString, default_port: i64) -> VarDictionary {
        address(&raw, default_port)
    }
    #[func(gd_self)]
    fn demux(this: Gd<Self>) -> Option<Obj> {
        demux(&this.upcast())
    }
    #[func(gd_self)]
    fn serves_enet(this: Gd<Self>) -> bool {
        serves(&this.upcast())
    }
    #[func(gd_self)]
    fn advertised_enet_port(this: Gd<Self>) -> i64 {
        let mut transport = this.upcast::<Object>();
        if !DUAL.extends(&transport) {
            return 0;
        }
        let enabled = if DUAL.own(&transport) & 2 != 0 {
            transport.call("serves_enet", &[]).booleanize()
        } else {
            serves(&transport)
        };
        if enabled {
            transport.get("_enet_bound_port").to()
        } else {
            0
        }
    }
    #[func(gd_self)]
    fn add_datagram_handler(this: Gd<Self>, port: i64, claim: Callable, handle: Callable) -> bool {
        let mut transport = this.upcast::<Object>();
        DUAL.extends(&transport) && add(&mut transport, port, claim, handle)
    }
}
