//! Private view packets for the arena games. Only a seated, ready peer
//! receives its own view. Request identity always comes from the transport.
use crate::game_frame::obj;
use crate::spectate_camera::host::controls;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
pub(crate) mod client;
type Send = fn(&Obj, i64, &PackedByteArray);
fn outgoing(bridge: &Obj, roam: bool) -> Option<(Send, i64)> {
    static DR: Stock = Stock::new("dr_net_bridge.gd", &["ask_spectate", "ask_roam", "_ask"]);
    static HS: Stock = Stock::new("hs_net_bridge.gd", &["ask_spectate", "ask_roam", "_ask"]);
    static MM: Stock = Stock::new("mm_net_bridge.gd", &["ask_spectate", "ask_roam", "_ask"]);
    static PH: Stock = Stock::new(
        "ph_net_bridge.gd",
        &["ask_spectate", "ask_spectate_roam", "_ask"],
    );
    let mask = if roam { 6 } else { 5 };
    #[cfg(feature = "deathrun")]
    if DR.extends(bridge) && DR.own(bridge) & mask == 0 {
        return Some((
            crate::deathrun_port::net::ask_view,
            if roam { 3 } else { 2 },
        ));
    }
    #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
    if HS.extends(bridge) && HS.own(bridge) & mask == 0 {
        return Some((
            crate::hide_seek_port::net::ask_view,
            if roam { 4 } else { 2 },
        ));
    }
    #[cfg(all(feature = "brain", feature = "doors", feature = "crowd"))]
    if MM.extends(bridge) && MM.own(bridge) & mask == 0 {
        return Some((crate::murder::net::ask_view, if roam { 3 } else { 2 }));
    }
    #[cfg(all(feature = "seek", feature = "brain"))]
    if PH.extends(bridge) && PH.own(bridge) & mask == 0 {
        return Some((super::prop_hunt::ask, 2));
    }
    None
}
fn id(key: &GString) -> i64 {
    let text = key.to_string();
    text.strip_prefix('u')
        .unwrap_or(&text)
        .parse()
        .unwrap_or_default()
}
fn key(session: i64) -> GString {
    if session == 0 {
        GString::new()
    } else {
        GString::from(&format!("u{session}"))
    }
}
fn lookup(bridge: &Obj, field: &str, id: i64) -> i64 {
    bridge
        .get(field)
        .to::<AnyDictionary>()
        .get(id)
        .map_or(0, |v| v.to())
}
fn host(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "game").and_then(|game| obj(&game, "spectate"))
}
pub(crate) fn changed(bridge: &Obj, viewer: &GString) -> Option<(i64, PackedByteArray)> {
    let session = id(viewer);
    let peer = lookup(bridge, "_peer_of_player", session);
    if peer <= 0
        || !bridge
            .get("_ready_peers")
            .to::<AnyDictionary>()
            .contains_key(peer)
    {
        return None;
    }
    let view = controls::make_view(&host(bridge)?, viewer)?;
    let mut w = Writer::new();
    w.write_varint(session);
    w.write_bits(view.get("mode").to::<i64>().clamp(0, 7), 3);
    for field in ["target", "killer"] {
        w.write_varint(id(&view.get(field).stringify()).max(0));
    }
    let p = view.get("death_position").to::<Vector3>();
    w.write_vec3_range([p.x, p.y, p.z], -512., 512., 24);
    Some((peer, PackedByteArray::from(w.bytes)))
}
pub(crate) fn receive(bridge: &mut Obj, r: &mut Reader) {
    let viewer = r.read_varint();
    let mode = r.read_bits(3);
    let target = r.read_varint();
    let killer = r.read_varint();
    let [x, y, z] = r.read_vec3_range(-512., 512., 24);
    if r.exhausted {
        return;
    }
    let Some(mut host) = host(bridge) else {
        return;
    };
    controls::apply(
        &mut host,
        &key(viewer),
        mode,
        &key(target),
        &key(killer),
        Vector3::new(x, y, z),
    );
    bridge.emit_signal("spectate_received", vslice![viewer, mode, target]);
}
pub(crate) fn step(
    bridge: &mut Obj,
    peer: i64,
    direction: i64,
    roam: bool,
) -> Option<PackedByteArray> {
    let session = lookup(bridge, "_player_of_peer", peer);
    if session == 0 {
        return None;
    }
    let mut host = host(bridge)?;
    let viewer = key(session);
    let result = if roam {
        controls::toggle(&mut host, &viewer)
    } else {
        controls::step(&mut host, &viewer, direction)
    };
    let result = result.try_to::<Obj>().ok()?;
    if result.get("ok").booleanize() {
        return None;
    }
    let message = obj(&result, "error")?.get("message").stringify();
    static DR: Stock = Stock::new("dr_net_bridge.gd", &["notice"]);
    static HS: Stock = Stock::new("hs_net_bridge.gd", &["notice"]);
    static MM: Stock = Stock::new("mm_net_bridge.gd", &["notice"]);
    static PH: Stock = Stock::new("ph_net_bridge.gd", &["notice"]);
    if [&DR, &HS, &MM, &PH]
        .iter()
        .any(|stock| stock.extends(bridge) && stock.own(bridge) != 0)
    {
        bridge.call("notice", vslice![peer, message]);
        return None;
    }
    let mut w = Writer::new();
    crate::net_bits::stream::write_text(&mut w, &message.to_string(), 256);
    Some(PackedByteArray::from(w.bytes))
}
pub(crate) fn ask(direction: i64, roam: bool) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(if roam { 3 } else { direction.clamp(-1, 1) + 1 }, 2);
    PackedByteArray::from(w.bytes)
}
