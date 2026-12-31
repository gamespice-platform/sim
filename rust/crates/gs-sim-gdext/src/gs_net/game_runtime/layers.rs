//! Map layer documents and ordered per-peer frame queues.
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{INode, Json, Node};
use godot::prelude::*;
type Obj = Gd<Object>;
static PIPE: Stock = Stock::new(
    "gs_game_map_layer_pipe.gd",
    &["push", "push_body", "pump", "busy", "forget"],
);
static LAYERS: Stock = Stock::new(
    "gs_game_map_layers.gd",
    &["_flush", "_drop_gone", "_announce"],
);
static DOCUMENT: Stock = Stock::new("gs_game_map_layer.gd", &["to_dict"]);
const DOC: i64 = 3;
const OPS: i64 = 4;
const EDIT: i64 = 5;
const PUT: i64 = 6;
fn field(host: &Obj, key: &str) -> Option<Obj> {
    host.get(key).try_to().ok()
}
fn number(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
fn map(host: &Obj, key: &str) -> VarDictionary {
    host.get(key).try_to().unwrap_or_default()
}
fn peers(host: &Obj, key: &str) -> Vec<i64> {
    map(host, key)
        .iter_shared()
        .map(|(k, _)| k.to::<i64>())
        .collect()
}
fn stock(hooks: &Stock, actor: &Obj, mask: u32) -> bool {
    hooks.extends(actor) && hooks.own(actor) & mask == 0
}
fn push(pipe: &Obj, peer: i64, message: Obj) {
    let mut out = map(pipe, "_out");
    let mut queue = out
        .get(peer)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    queue.push(&message.to_variant());
    out.set(peer, &queue);
}
fn body(pipe: &mut Obj, peer: i64, kind: i64, seq: i64, name: GString, data: PackedByteArray) {
    let Some(mut factory) = field(pipe, "_factory") else {
        return;
    };
    let piece = number(pipe, "piece").max(1) as usize;
    for (part, bytes) in data.as_slice().chunks(piece).enumerate() {
        let Ok(mut message) = factory.call("new", &[]).try_to::<Obj>() else {
            return;
        };
        message.set("kind", &kind.to_variant());
        message.set("seq", &seq.to_variant());
        message.set("map", &name.to_variant());
        message.set("offset", &((part * piece) as i64).to_variant());
        message.set("total", &(data.len() as i64).to_variant());
        message.set("data", &PackedByteArray::from(bytes).to_variant());
        if PIPE.own(pipe) & 1 != 0 {
            pipe.call("push", vslice![peer, message]);
        } else {
            push(pipe, peer, message);
        }
    }
}
fn queue(pipe: &mut Obj, peer: i64, kind: i64, seq: i64, name: GString, data: PackedByteArray) {
    if stock(&PIPE, pipe, 2) {
        body(pipe, peer, kind, seq, name, data);
    } else {
        pipe.call("push_body", vslice![peer, kind, seq, name, data]);
    }
}
pub(super) fn send(net: &mut Obj, message: Obj, peer: i64) -> Variant {
    #[cfg(feature = "net_core")]
    {
        static SEND: Stock = Stock::new("gs_net_manager.gd", &["send"]);
        if stock(&SEND, net, 1)
            && let (Some(result), Some(probe)) =
                (field(net, "_packet_result"), field(net, "_packet_probe"))
        {
            return crate::net_packets::GSSimNetPackets {}.send(
                net.clone(),
                message.to_variant(),
                peer,
                crate::net_bits::stream::GSSimNetWriter::new_gd().upcast(),
                result,
                probe,
            );
        }
    }
    net.call("send", vslice![message, peer])
}
fn pump(pipe: &mut Obj, delta: f64) {
    let Some(mut net) = field(pipe, "_net") else {
        return;
    };
    let credit = (crate::game_frame::num(pipe, "_credit")
        + delta * crate::game_frame::num(pipe, "rate"))
    .min(8.);
    let frames = credit as i64;
    pipe.set("_credit", &(credit - frames as f64).to_variant());
    let mut out = map(pipe, "_out");
    for peer in peers(pipe, "_out") {
        let Some(mut queue) = out.get(peer).and_then(|v| v.try_to::<VarArray>().ok()) else {
            continue;
        };
        for _ in 0..frames {
            let Some(message) = queue.pop_front().and_then(|v| v.try_to::<Obj>().ok()) else {
                break;
            };
            let result = send(&mut net, message, peer);
            if let Ok(result) = result.try_to::<Obj>()
                && !result.get("ok").booleanize()
                && let Some(mut log) = field(pipe, "_log_script")
            {
                let why =
                    field(&result, "error").map_or(Variant::nil(), |error| error.get("message"));
                log.call(
                    "debug",
                    vslice![
                        "game.map_layer",
                        "frame not sent",
                        vdict! {"peer"=>peer,"why"=>why}
                    ],
                );
            }
        }
        if queue.is_empty() {
            out.remove(peer);
        }
    }
}
fn key(peer: i64, kind: i64) -> GString {
    GString::from(&format!("{peer}|{kind}"))
}
fn take(pipe: &Obj, m: &Obj) -> PackedByteArray {
    let peer = number(m, "sender_peer_id");
    let key = key(peer, number(m, "kind"));
    let seq = number(m, "seq");
    let total = number(m, "total");
    let offset = number(m, "offset");
    let cap = number(pipe, "max_body");
    if cap > 0 && total > cap {
        return PackedByteArray::new();
    }
    let mut incoming = map(pipe, "_in");
    if offset == 0 {
        incoming.set(
            &key,
            vdict! {"seq"=>seq,"total"=>total,"data"=>PackedByteArray::new()},
        );
    }
    let Some(mut row) = incoming
        .get(&key)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return PackedByteArray::new();
    };
    let mut got = row.at("data").to::<PackedByteArray>();
    if row.at("seq").to::<i64>() != seq
        || row.at("total").to::<i64>() != total
        || got.len() as i64 != offset
    {
        incoming.remove(&key);
        return PackedByteArray::new();
    }
    got.extend_array(&m.get("data").to::<PackedByteArray>());
    if (got.len() as i64) < total {
        row.set("data", got);
        return PackedByteArray::new();
    }
    incoming.remove(&key);
    got
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimGameMapPipe {}
#[godot_api]
impl GSSimGameMapPipe {
    #[func(gd_self)]
    fn busy(this: Gd<Self>) -> bool {
        !map(&this.upcast(), "_out").is_empty()
    }
    #[func(gd_self)]
    fn push(this: Gd<Self>, peer: i64, m: Obj) {
        push(&this.upcast(), peer, m);
    }
    #[func(gd_self)]
    fn push_body(
        this: Gd<Self>,
        peer: i64,
        kind: i64,
        seq: i64,
        map: GString,
        data: PackedByteArray,
    ) {
        body(&mut this.upcast(), peer, kind, seq, map, data);
    }
    #[func(gd_self)]
    fn pump(this: Gd<Self>, delta: f64) {
        pump(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn take(this: Gd<Self>, m: Obj) -> PackedByteArray {
        take(&this.upcast(), &m)
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, peer: i64) {
        let pipe = this.upcast::<Object>();
        map(&pipe, "_out").remove(peer);
        let mut incoming = map(&pipe, "_in");
        for kind in [DOC, OPS, EDIT, PUT] {
            incoming.remove(&key(peer, kind));
        }
    }
    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        let pipe = this.upcast::<Object>();
        map(&pipe, "_in").clear();
        map(&pipe, "_out").clear();
    }
}
fn doc(layer: &mut Obj) -> VarDictionary {
    if !stock(&DOCUMENT, layer, 1) {
        return layer.call("to_dict", &[]).to();
    }
    let mut out = vdict! {"format"=>"gs-map-layer","version"=>1,"map"=>layer.get("map_id")};
    let items = map(layer, "_items");
    for key in [
        "props",
        "spawns",
        "weapons",
        "zones",
        "control_points",
        "volumes",
        "entities",
        "map_props",
    ] {
        if let Some(value) = items.get(key)
            && !value.to::<AnyDictionary>().is_empty()
        {
            out.set(key, value.call("duplicate", vslice![true]));
        }
    }
    let world = layer.get("_world_ops");
    if !world.call("is_empty", &[]).booleanize() {
        out.set("world", world.call("duplicate", vslice![true]));
    }
    out
}
fn encode(data: VarDictionary, sorted: bool) -> PackedByteArray {
    let text = Json::stringify_ex(&data.to_variant())
        .sort_keys(sorted)
        .done()
        .to_string();
    let raw = PackedByteArray::from(text.as_bytes());
    let packed = raw
        .to_variant()
        .call("compress", vslice![1])
        .to::<PackedByteArray>();
    let mut out = PackedByteArray::from(&(raw.len() as u32).to_le_bytes()[..]);
    out.extend((packed.len() as u32).to_le_bytes());
    out.extend_array(&packed);
    out
}
fn flush(host: &mut Obj) {
    host.set("_flushing", &false.to_variant());
    let whole = host.get("_whole").booleanize();
    let dirty = map(host, "_dirty");
    if !whole && dirty.is_empty() {
        return;
    }
    host.set("_whole", &false.to_variant());
    host.set("_dirty", &VarDictionary::new().to_variant());
    let (Some(net), Some(mut layer), Some(mut pipe)) = (
        field(host, "_net"),
        field(host, "layer"),
        field(host, "_pipe"),
    ) else {
        return;
    };
    let name = layer.get("map_id").to::<GString>();
    if net.get("is_server").booleanize() {
        let seq = number(host, "_rev") + 1;
        host.set("_rev", &seq.to_variant());
        host.call("_drop_gone", &[]);
        let viewers = peers(host, "_viewers");
        if whole {
            for peer in viewers {
                host.call("_announce", vslice![peer]);
            }
        } else if !viewers.is_empty() {
            let payload = encode(vdict! {"ops"=>dirty.values_array()}, false);
            for peer in viewers {
                queue(&mut pipe, peer, OPS, seq, name.clone(), payload.clone());
            }
            host.clone().cast::<Node>().set_process(true);
        }
    } else if host.get("_synced").booleanize() {
        let seq = number(host, "_seq") + 1;
        host.set("_seq", &seq.to_variant());
        if whole {
            host.set("_unacked", &vdict! {"*"=>seq}.to_variant());
            queue(&mut pipe, 0, PUT, seq, name, encode(doc(&mut layer), true));
        } else {
            let mut pending = map(host, "_unacked");
            for (key, _) in dirty.iter_shared() {
                pending.set(key, seq);
            }
            queue(
                &mut pipe,
                0,
                EDIT,
                seq,
                name,
                encode(vdict! {"ops"=>dirty.values_array()}, false),
            );
        }
        host.clone().cast::<Node>().set_process(true);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameMapLayers {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimGameMapLayers {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        let Some(mut pipe) = field(&host, "_pipe") else {
            node.set_process(false);
            return;
        };
        if !map(&host, "_owed").is_empty() {
            if LAYERS.own(&host) & 1 != 0 {
                host.call("_flush", &[]);
            } else {
                flush(&mut host);
            }
            if let (Some(mut wants), Some(mut layer)) =
                (field(&host, "_wants"), field(&host, "layer"))
            {
                let mut owed = map(&host, "_owed");
                for peer in peers(&host, "_owed") {
                    if crate::gs_combat::resolve::allow_peer(&mut wants, peer) {
                        owed.remove(peer);
                        queue(
                            &mut pipe,
                            peer,
                            DOC,
                            number(&host, "_rev"),
                            layer.get("map_id").to(),
                            encode(doc(&mut layer), true),
                        );
                    }
                }
            }
        }
        if stock(&PIPE, &pipe, 4) {
            pump(&mut pipe, delta);
        } else {
            pipe.call("pump", vslice![delta]);
        }
        let busy = if stock(&PIPE, &pipe, 8) {
            !map(&pipe, "_out").is_empty()
        } else {
            pipe.call("busy", &[]).booleanize()
        };
        node.set_process(busy || !map(&host, "_owed").is_empty());
    }
}
#[godot_api]
impl GSSimGameMapLayers {
    #[func(gd_self)]
    fn _flush(this: Gd<Self>) {
        flush(&mut this.upcast());
    }
}
