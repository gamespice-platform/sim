//! Map layer documents and ordered per-peer frame queues.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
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
    &[
        "_flush",
        "_drop_gone",
        "_announce",
        "_on_message",
        "_serve",
        "_follow",
        "_send",
        "_forget",
        "_want",
        "_may",
        "_answer",
    ],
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
pub(crate) fn send(net: &mut Obj, message: Obj, peer: i64) -> Variant {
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
                        vdict! {"peer"=>peer,"why"=>&why}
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
            &vdict! {"seq"=>seq,"total"=>total,"data"=>&PackedByteArray::new()},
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
        row.set("data", &got);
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
    let mut out = vdict! {"format"=>"gs-map-layer","version"=>1,"map"=>&layer.get("map_id")};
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
            out.set(key, &value.call("duplicate", vslice![true]));
        }
    }
    let world = layer.get("_world_ops");
    if !world.call("is_empty", &[]).booleanize() {
        out.set("world", &world.call("duplicate", vslice![true]));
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
        if LAYERS.own(host) & 2 != 0 {
            host.call("_drop_gone", &[]);
        } else {
            drop_gone(host);
        }
        let viewers = peers(host, "_viewers");
        if whole {
            for peer in viewers {
                announce(host, peer);
            }
        } else if !viewers.is_empty() {
            let payload = encode(vdict! {"ops"=>&dirty.values_array()}, false);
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
                pending.set(&key, seq);
            }
            queue(
                &mut pipe,
                0,
                EDIT,
                seq,
                name,
                encode(vdict! {"ops"=>&dirty.values_array()}, false),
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
    fn _send(this: Gd<Self>, peer: i64, m: Obj) {
        push_stock(&mut this.upcast(), peer, m);
    }
    #[func(gd_self)]
    fn _drop_gone(this: Gd<Self>) {
        drop_gone(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _forget(this: Gd<Self>, peer: i64) {
        forget_stock(&mut this.upcast(), peer);
    }
    #[func(gd_self)]
    fn _announce(this: Gd<Self>, peer: i64) {
        announce_stock(&mut this.upcast(), peer);
    }
    #[func(gd_self)]
    fn _may(this: Gd<Self>, peer: i64, op: GString, #[opt(default = true)] tell: bool) -> bool {
        let _entered = crate::stock::entered(&this, "_may");
        may(&mut this.upcast(), peer, &op.to_string(), tell)
    }
    #[func(gd_self)]
    fn _answer(
        this: Gd<Self>,
        peer: i64,
        seq: i64,
        res: Obj,
        #[opt(default=&GString::new())] done: GString,
    ) {
        let _entered = crate::stock::entered(&this, "_answer");
        answer(&mut this.upcast(), peer, seq, res.to_variant(), &done)
    }
    #[func(gd_self)]
    fn _serve(this: Gd<Self>, m: Obj) {
        serve(&mut this.upcast(), &m);
    }
    #[func(gd_self)]
    fn _follow(this: Gd<Self>, m: Obj) {
        follow(&mut this.upcast(), &m);
    }
    #[func(gd_self)]
    fn _want(this: Gd<Self>) {
        want_stock(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _on_message(this: Gd<Self>, message: Obj) {
        receive(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _flush(this: Gd<Self>) {
        flush(&mut this.upcast());
    }
}

fn push_stock(host: &mut Obj, peer: i64, message: Obj) {
    if let Some(mut pipe) = field(host, "_pipe") {
        if stock(&PIPE, &pipe, 1) {
            push(&pipe, peer, message);
        } else {
            pipe.call("push", vslice![peer, message]);
        }
    }
    host.clone().cast::<Node>().set_process(true);
}
fn transmit(host: &mut Obj, peer: i64, message: Obj) {
    if LAYERS.own(host) & 64 != 0 {
        host.call("_send", vslice![peer, message]);
    } else {
        push_stock(host, peer, message);
    }
}
fn frame(host: &Obj, kind: i64) -> Option<Obj> {
    let mut message = field(host, "_layer_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    message.set("kind", &kind.to_variant());
    Some(message)
}
fn announce(host: &mut Obj, peer: i64) {
    if LAYERS.own(host) & 4 != 0 {
        host.call("_announce", vslice![peer]);
    } else {
        announce_stock(host, peer);
    }
}
fn announce_stock(host: &mut Obj, peer: i64) {
    let (Some(mut layer), Some(mut message)) = (field(host, "layer"), frame(host, 1)) else {
        return;
    };
    let seq = number(host, "_rev");
    if number(host, "_text_rev") != seq {
        let text = if layer.call("is_empty", &[]).booleanize() {
            GString::new()
        } else {
            Json::stringify(&doc(&mut layer).to_variant())
        };
        host.set("_text", &text.to_variant());
        host.set("_text_rev", &seq.to_variant());
    }
    let text = host.get("_text").to::<GString>();
    message.set("seq", &seq.to_variant());
    message.set("map", &layer.get("map_id"));
    message.set("size", &(text.to_string().len() as i64).to_variant());
    let hash = if text.is_empty() {
        GString::new().to_variant()
    } else {
        text.to_variant().call("sha256_text", &[])
    };
    message.set("hash", &hash);
    transmit(host, peer, message);
}
fn forget(host: &mut Obj, peer: i64) {
    if LAYERS.own(host) & 128 != 0 {
        host.call("_forget", vslice![peer]);
    } else {
        forget_stock(host, peer);
    }
}
fn forget_stock(host: &mut Obj, peer: i64) {
    map(host, "_viewers").remove(peer);
    map(host, "_owed").remove(peer);
    let Some(mut pipe) = field(host, "_pipe") else {
        return;
    };
    if stock(&PIPE, &pipe, 16) {
        map(&pipe, "_out").remove(peer);
        let mut incoming = map(&pipe, "_in");
        for kind in [DOC, OPS, EDIT, PUT] {
            incoming.remove(&key(peer, kind));
        }
    } else {
        pipe.call("forget", vslice![peer]);
    }
}
fn drop_gone(host: &mut Obj) {
    let Some(net) = field(host, "_net") else {
        return;
    };
    let live = net.get("_peers");
    for peer in peers(host, "_viewers") {
        if !live.call("has", &[peer.to_variant()]).booleanize() {
            forget(host, peer);
        }
    }
}
fn want_stock(host: &mut Obj) {
    host.set("_synced", &false.to_variant());
    map(host, "_dirty").clear();
    host.set("_whole", &false.to_variant());
    if let Some(message) = frame(host, 2) {
        transmit(host, 0, message);
    }
}
fn want(host: &mut Obj) {
    if LAYERS.own(host) & 256 != 0 {
        host.call("_want", &[]);
    } else {
        want_stock(host);
    }
}
fn incoming(host: &Obj, message: &Obj) -> PackedByteArray {
    let Some(mut pipe) = field(host, "_pipe") else {
        return PackedByteArray::new();
    };
    static READ: Stock = Stock::new("gs_game_map_layer_pipe.gd", &["take"]);
    if stock(&READ, &pipe, 1) {
        take(&pipe, message)
    } else {
        pipe.call("take", vslice![*message]).to()
    }
}
fn flush_now(host: &mut Obj) {
    if LAYERS.own(host) & 1 != 0 {
        host.call("_flush", &[]);
    } else {
        flush(host);
    }
}
fn may(host: &mut Obj, peer: i64, op: &str, tell: bool) -> bool {
    if LAYERS.own(host) & 512 != 0 {
        return host.call("_may", vslice![peer, op, tell]).booleanize();
    }
    let permit = host
        .get("permit_fn")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid);
    let yes = if let Some(permit) = permit {
        permit.call(vslice![peer, op]).booleanize()
    } else {
        field(host, "_net")
            .filter(|net| net.has_meta("gs_workbench_remote"))
            .and_then(|net| net.get_meta("gs_workbench_remote").try_to::<Obj>().ok())
            .is_some_and(|mut remote| super::workbench::permits(&mut remote, peer, op))
    };
    if !yes
        && tell
        && let Some(mut limiter) = field(host, "_warns")
        && crate::gs_combat::resolve::allow_peer(&mut limiter, peer)
        && let Some(mut logger) = field(host, "_layer_log")
    {
        logger.call(
            "warn",
            vslice![
                host.get("CHANNEL"),
                "map layer request refused",
                vdict! {"peer"=>peer,"op"=>op}
            ],
        );
    }
    yes
}
fn answer(host: &mut Obj, peer: i64, seq: i64, res: Variant, done: &GString) {
    if LAYERS.own(host) & 1024 != 0 {
        host.call("_answer", vslice![peer, seq, res, *done]);
        return;
    }
    let (Ok(result), Some(mut message)) = (res.try_to::<Obj>(), frame(host, 8)) else {
        return;
    };
    let ok = result.get("ok").booleanize();
    let text = if ok {
        done.clone()
    } else {
        let why =
            field(&result, "error").map_or_else(GString::new, |err| err.get("message").stringify());
        GString::from(
            why.to_string()
                .chars()
                .take(200)
                .collect::<String>()
                .as_str(),
        )
    };
    message.set("seq", &seq.to_variant());
    message.set("ok", &ok.to_variant());
    message.set("text", &text.to_variant());
    transmit(host, peer, message);
}
fn serve(host: &mut Obj, message: &Obj) {
    let peer = number(message, "sender_peer_id");
    let kind = number(message, "kind");
    let seq = number(message, "seq");
    match kind {
        0 => {
            forget(host, peer);
            flush_now(host);
            map(host, "_viewers").set(peer, true);
            announce(host, peer);
        }
        2 if map(host, "_viewers").contains_key(peer) => {
            flush_now(host);
            map(host, "_owed").set(peer, true);
            host.clone().cast::<Node>().set_process(true);
        }
        EDIT | PUT | 7 => {
            let save = kind == 7;
            let op = if save { "save" } else { "set" };
            if !may(host, peer, op, true) {
                if save || number(message, "offset") == 0 {
                    let Some(mut result) = field(host, "_layer_result") else {
                        return;
                    };
                    let why = if save {
                        "you may not save this map"
                    } else {
                        "you may not edit this map"
                    };
                    let denied = crate::net_glue::fail(&mut result, &"forbidden".to_variant(), why);
                    answer(host, peer, seq, denied, &GString::new());
                }
                return;
            }
            if save {
                let written = host.call("save", &[]);
                answer(host, peer, seq, written, &GString::from("saved"));
            } else {
                let body = incoming(host, message);
                if !body.is_empty() {
                    let edited = host.call("_edit_from", vslice![peer, *message, body]);
                    answer(host, peer, seq, edited, &GString::new());
                }
            }
        }
        _ => {}
    }
}
fn follow(host: &mut Obj, message: &Obj) {
    let seq = number(message, "seq");
    match number(message, "kind") {
        1 => {
            host.set("_announced", &message.to_variant());
            map(host, "_unacked").clear();
            host.call("_take_announced", &[]);
        }
        DOC => {
            let body = incoming(host, message);
            if body.is_empty() {
                return;
            }
            host.set("_wanted", &(-1i64).to_variant());
            let (Some(announced), Some(layer), Some(mut wire)) = (
                field(host, "_announced"),
                field(host, "layer"),
                field(host, "_wire_doc"),
            ) else {
                return;
            };
            if announced.get("map") != message.get("map") {
                return;
            }
            let decoded = wire.call(
                "decode_text",
                vslice![body, "map layer", layer.get("max_bytes")],
            );
            if !crate::net_glue::prop(&decoded, "ok").booleanize() {
                return;
            }
            let text = crate::net_glue::prop(&decoded, "value");
            if seq == number(&announced, "seq") {
                let hash = announced.get("hash");
                if text.call("sha256_text", &[]) != hash {
                    return;
                }
                host.call("_cache_put", vslice![hash, text]);
            }
            host.call("_replace", vslice![message.get("map"), text, seq]);
        }
        OPS => {
            let body = incoming(host, message);
            if !body.is_empty() && host.get("_synced").booleanize() {
                host.call("_follow_ops", vslice![*message, body]);
            }
        }
        8 => {
            let mut pending = map(host, "_unacked");
            for (key, value) in pending
                .keys_array()
                .iter_shared()
                .map(|key| {
                    let value = pending.at(&key);
                    (key, value)
                })
                .collect::<Vec<_>>()
            {
                if value.to::<i64>() <= seq {
                    pending.remove(&key);
                }
            }
            let text = message.get("text");
            if message.get("ok").booleanize() {
                if text == "saved".to_variant()
                    && let Some(layer) = field(host, "layer")
                {
                    host.emit_signal("saved", &[layer.get("map_id")]);
                }
            } else {
                host.emit_signal("refused", &[text]);
                want(host);
            }
        }
        _ => {}
    }
}
fn receive(host: &mut Obj, message: &Obj) {
    let Some(net) = field(host, "_net") else {
        return;
    };
    if net.get("is_server").booleanize() {
        if LAYERS.own(host) & 16 != 0 {
            host.call("_serve", vslice![*message]);
        } else {
            serve(host, message);
        }
    } else if LAYERS.own(host) & 32 != 0 {
        host.call("_follow", vslice![*message]);
    } else {
        follow(host, message);
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let (Some(mut host), Some(method), Ok(message)) = (
        handler.object(),
        handler.method_name(),
        message.try_to::<Obj>(),
    ) else {
        return false;
    };
    if method != "_on_message" || !stock(&LAYERS, &host, 8) {
        return false;
    }
    receive(&mut host, &message);
    true
}
