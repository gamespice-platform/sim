//! The house's reliable events, including each player's private progress.
//! While levels are in flight their owner gets those first, then the held messages.
use super::{GSSimLmBridge, Obj, m};
use crate::{net_bits::stream::write_text, stock::Stock};
use godot::{
    builtin::{AnyArray, AnyDictionary},
    classes::Json,
    prelude::*,
};
use gs_sim_snapshot::{Reader, Writer};
static CHANNEL: m::Channel = m::Channel {
    event: "LmEvent",
    request: "LmRequest",
    event_name: "lookatme.event",
    request_name: "lookatme.request",
    request_bits: 4,
};
static BRIDGE: Stock = Stock::new(
    "lm_net_bridge.gd",
    &[
        "_on_event",
        "_on_request",
        "_send_progress",
        "_tell",
        "_ask",
        "_tell_key",
        "_broadcast",
    ],
);

pub(crate) fn ask_say(bridge: &Obj, channel: &StringName, text: &GString) {
    let request = vdict! {"action"=>"say","channel"=>&GString::from(channel),"text"=>text};
    CHANNEL.ask(bridge, 1, &body(&request.to_variant()));
}
fn body(data: &Variant) -> PackedByteArray {
    let json = Json::stringify(data);
    let mut w = Writer::new();
    write_text(&mut w, &json.to_string(), 60000);
    PackedByteArray::from(w.bytes)
}
fn read(bytes: &PackedByteArray) -> VarDictionary {
    let mut r = Reader::new(bytes.as_slice());
    let text = PackedByteArray::from(r.read_bytes(60000)).get_string_from_utf8();
    if r.exhausted {
        return VarDictionary::new();
    }
    Json::parse_string(&text).try_to().unwrap_or_default()
}
pub(crate) fn tell(bridge: &Obj, peer: i64, kind: i64, data: Variant) {
    if peer <= 0 || m::held(bridge, "net").is_none() {
        return;
    }
    if BRIDGE.own(bridge) & 8 != 0 {
        bridge
            .clone()
            .call("_tell", &[peer.to_variant(), kind.to_variant(), data]);
        return;
    }
    if kind != 0
        && let Some(out) = bridge.get("_house_out").to::<AnyDictionary>().get(peer)
        && let Ok(state) = out.try_to::<AnyDictionary>()
        && let Some(mut held) = state.get("held")
    {
        held.call("append", &[varray![kind, &data].to_variant()]);
        return;
    }
    CHANNEL.tell(bridge, peer, kind, &body(&data));
}
fn private(bridge: &Obj, key: &StringName, kind: i64, data: Variant) {
    if BRIDGE.own(bridge) & 32 != 0 {
        bridge
            .clone()
            .call("_tell_key", &[key.to_variant(), kind.to_variant(), data]);
        return;
    }
    let peer = bridge
        .get("_peer_of_key")
        .to::<AnyDictionary>()
        .get(key)
        .map_or(0, |v| v.to::<i64>());
    if peer > 0
        && bridge
            .get("_ready_peers")
            .to::<AnyDictionary>()
            .contains_key(peer)
    {
        tell(bridge, peer, kind, data);
    }
}
fn progress(bridge: &Obj, key: &StringName) {
    if BRIDGE.own(bridge) & 4 != 0 {
        bridge.clone().call("_send_progress", &[key.to_variant()]);
        return;
    }
    let Some(game) = m::held(bridge, "game") else {
        return;
    };
    let Some(player) = game
        .get("players")
        .to::<AnyDictionary>()
        .get(key)
        .and_then(|v| m::object(&v))
    else {
        return;
    };
    let mut data = VarDictionary::new();
    for field in ["level", "best", "won", "holds"] {
        data.set(field, &player.get(field));
    }
    for field in ["opened", "used", "taken", "fired"] {
        data.set(field, player.get(field).to::<AnyDictionary>().keys_array());
    }
    private(bridge, key, 4, data.to_variant());
}
fn apply(bridge: &mut Obj, game: &Obj, data: VarDictionary) {
    let Some(mut player) = game
        .get("players")
        .to::<AnyDictionary>()
        .get(&bridge.get("local_key"))
        .and_then(|v| m::object(&v))
    else {
        return;
    };
    for name in ["level", "best"] {
        if let Some(value) = data.get(name) {
            player.set(
                name,
                &(value.try_to_relaxed::<i64>().unwrap_or_default()).to_variant(),
            );
        }
    }
    if let Some(won) = data.get("won") {
        player.set("won", &won.booleanize().to_variant());
    }
    player.get("holds").call(
        "assign",
        &[data
            .get("holds")
            .unwrap_or_else(|| VarArray::new().to_variant())],
    );
    for name in ["opened", "used", "taken", "fired"] {
        let mut set = VarDictionary::new();
        if let Some(values) = data.get(name).and_then(|v| v.try_to::<AnyArray>().ok()) {
            for id in values.iter_shared() {
                set.set(&id.stringify(), true);
            }
        }
        player.set(name, &set.to_variant());
    }
    if let Ok(ticker) = game
        .get("_ticker")
        .try_to::<Gd<super::super::tick::GSSimLookAtMeTick>>()
    {
        ticker.bind().doors(game.clone(), player);
    }
    bridge.emit_signal("progress_received", &[data.to_variant()]);
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let Some(mut bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge) {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    let Some(name) = crate::net_packets::stock_name(&message) else {
        return false;
    };
    let method = handler.method_name().unwrap_or_default().to_string();
    match (name.stringify().to_string().as_str(), method.as_str()) {
        ("lookatme.event", "_on_event") if BRIDGE.own(&bridge) & 1 == 0 => {
            told(&mut bridge, &message)
        }
        ("lookatme.request", "_on_request") if BRIDGE.own(&bridge) & 2 == 0 => {
            asked(&mut bridge, &message);
            true
        }
        _ => false,
    }
}
/// A client's PROGRESS, SAY, CHAT or SOUND. False for the kinds that build the world, which are the script's.
fn told(bridge: &mut Obj, message: &Obj) -> bool {
    let kind = m::int(message, "kind");
    if !(4..=7).contains(&kind) {
        return false;
    }
    let (Some(game), Some(net)) = (m::held(bridge, "game"), m::held(bridge, "net")) else {
        return true;
    };
    if net.get("is_server").booleanize() {
        return true;
    }
    let data = read(&message.get("body").to());
    match kind {
        4 => apply(bridge, &game, data),
        5 => {
            let signal = if data.get("notice").is_some_and(|v| v.booleanize()) {
                "notice_received"
            } else {
                "said"
            };
            bridge.emit_signal(signal, &[text_of(&data, "text", "").to_variant()]);
        }
        6 => {
            bridge.emit_signal("chat_received", &[data.to_variant()]);
        }
        _ => {
            bridge.emit_signal(
                "sound_received",
                &[StringName::from(&text_of(&data, "id", "")).to_variant()],
            );
        }
    }
    true
}
fn text_of(data: &VarDictionary, key: &str, missing: &str) -> GString {
    data.get(key)
        .map_or_else(|| GString::from(missing), |v| v.stringify())
}
/// One request of a client, on the server: READY (0), ACT (1) or LEVELS (2).
fn asked(bridge: &mut Obj, message: &Obj) {
    if !m::held(bridge, "net").is_some_and(|net| net.get("is_server").booleanize()) {
        return;
    }
    let peer = m::int(message, "sender_peer_id");
    match m::int(message, "kind") {
        0 => {
            bridge.call("_admit", &[peer.to_variant()]);
        }
        1 => act(bridge, peer, &message.get("body").to()),
        2 => acknowledged(bridge, peer, &read(&message.get("body").to())),
        _ => {}
    }
}
fn act(bridge: &mut Obj, peer: i64, bytes: &PackedByteArray) {
    let Some(key) = bridge
        .get("_key_of_peer")
        .to::<AnyDictionary>()
        .get(peer)
        .map(|v| StringName::from(&v.stringify()))
        .filter(|key| !key.is_empty())
    else {
        return;
    };
    let Some(mut game) = m::held(bridge, "game") else {
        return;
    };
    let args = read(bytes);
    let who = key.to_variant();
    match text_of(&args, "action", "").to_string().as_str() {
        // Offline the click is "E landed on something"; here only the server knows, so it tells the presser.
        "use" => {
            if !game.call("interact", &[who]).stringify().is_empty() {
                tell(bridge, peer, 7, vdict! {"id"=>"click"}.to_variant());
            }
        }
        "flashlight" => {
            let on = args.get("on").is_none_or(|v| v.booleanize());
            game.call("set_flashlight", &[who, on.to_variant()]);
        }
        "spook" => {
            let amount = args
                .get("amount")
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0);
            game.call("spook", &[who, amount.to_variant()]);
        }
        "command" => {
            let mut reply = game
                .call("command", &[who, text_of(&args, "text", "").to_variant()])
                .stringify();
            if reply.is_empty() {
                reply = GString::from("Nothing called that");
            }
            tell(bridge, peer, 5, vdict! {"text"=>&reply}.to_variant());
            progress(bridge, &key);
        }
        "say" => {
            let channel = StringName::from(&text_of(&args, "channel", "all"));
            bridge.emit_signal(
                "say_requested",
                &[
                    peer.to_variant(),
                    channel.to_variant(),
                    text_of(&args, "text", "").to_variant(),
                ],
            );
        }
        _ => {}
    }
}
/// The most LEVEL bytes a peer may have been sent and not acknowledged (`LEVEL_WINDOW` in the script).
const LEVEL_WINDOW: usize = 32768;
fn house_out(bridge: &Obj, peer: i64) -> Option<VarDictionary> {
    bridge
        .get("_house_out")
        .to::<AnyDictionary>()
        .get(peer)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .filter(|out| !out.is_empty())
}
fn count(data: &VarDictionary, key: &str, missing: i64) -> i64 {
    data.get(key)
        .map_or(missing, |v| v.try_to_relaxed::<i64>().unwrap_or(0))
}
/// How many LEVELs of the HELLO numbered `serial` a client holds. An ack for an older house, or a count it was never
/// sent, moves nothing.
fn acknowledged(bridge: &Obj, peer: i64, args: &VarDictionary) {
    let Some(mut out) = house_out(bridge, peer) else {
        return;
    };
    if count(args, "serial", -1) != count(&out, "serial", 0) {
        return;
    }
    let (acked, sent) = (count(&out, "acked", 0), count(&out, "sent", 0));
    out.set("acked", count(args, "got", 0).max(acked).min(sent));
    pump(bridge, peer);
}
/// Sends the peer's next LEVELs while what it has not acknowledged stays under the window (one always goes when nothing
/// is outstanding); after the last, what was held for it.
fn pump(bridge: &Obj, peer: i64) {
    let Some(mut out) = house_out(bridge, peer) else {
        return;
    };
    let wires: Vec<PackedByteArray> = out
        .get("wires")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .map(|wires| wires.iter_shared().map(|w| w.to()).collect())
        .unwrap_or_default();
    let acked = count(&out, "acked", 0).max(0) as usize;
    let mut sent = count(&out, "sent", 0).max(0) as usize;
    let mut outstanding: usize = wires
        .iter()
        .take(sent)
        .skip(acked)
        .map(PackedByteArray::len)
        .sum();
    while let Some(wire) = wires.get(sent) {
        if sent > acked && outstanding + wire.len() > LEVEL_WINDOW {
            return;
        }
        CHANNEL.tell(bridge, peer, 1, wire);
        outstanding += wire.len();
        sent += 1;
        out.set("sent", sent as i64);
    }
    if let Ok(mut houses) = bridge.get("_house_out").try_to::<VarDictionary>() {
        houses.remove(peer);
    }
    let Some(held) = out.get("held").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    for item in held.iter_shared() {
        let Ok(item) = item.try_to::<AnyArray>() else {
            continue;
        };
        if let (Some(kind), Some(data)) = (item.get(0), item.get(1)) {
            tell(bridge, peer, kind.to(), data);
        }
    }
}
#[godot_api(secondary)]
impl GSSimLmBridge {
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        asked(&mut this.upcast(), &message);
    }
    /// What the client's `_on_event` leaves to native: PROGRESS, SAY, CHAT and SOUND.
    #[func(gd_self)]
    fn _on_told(this: Gd<Self>, message: Obj) {
        told(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _pump_house(this: Gd<Self>, peer_id: i64) {
        pump(&this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _send_progress(this: Gd<Self>, key: StringName) {
        let _entered = crate::stock::entered(&this, "_send_progress");
        progress(&this.upcast(), &key);
    }
    #[func(gd_self)]
    fn _progress_changed(this: Gd<Self>, key: StringName, _what: GString) {
        progress(&this.upcast(), &key);
    }
    #[func(gd_self)]
    fn _level_done(this: Gd<Self>, key: StringName, _number: i64) {
        this.upcast::<Object>()
            .call_deferred("_send_progress", &[key.to_variant()]);
    }
    #[func(gd_self)]
    fn _said(this: Gd<Self>, key: StringName, text: GString) {
        private(&this.upcast(), &key, 5, vdict! {"text"=>&text}.to_variant());
    }
    #[func(gd_self)]
    fn _tell_key(this: Gd<Self>, key: StringName, kind: i64, data: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_tell_key");
        private(&this.upcast(), &key, kind, data.to_variant());
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, data: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_tell");
        tell(&this.upcast(), peer_id, kind, data.to_variant());
    }
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, data: VarDictionary) {
        if data.is_empty() {
            return;
        }
        let bridge = this.upcast::<Object>();
        let peers = bridge.get("_ready_peers").to::<AnyDictionary>();
        for peer in peers.keys_array().iter_shared() {
            tell(&bridge, peer.to(), kind, data.to_variant());
        }
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, data: VarDictionary) {
        CHANNEL.ask(&this.upcast(), kind, &body(&data.to_variant()));
    }
    #[func(gd_self)]
    fn _emit(this: Gd<Self>, peer_id: i64, event: Obj) {
        CHANNEL.tell(
            &this.upcast(),
            peer_id,
            m::int(&event, "kind"),
            &event.get("body").to(),
        );
    }
    #[func(gd_self)]
    fn notice(this: Gd<Self>, peer_id: i64, text: GString) {
        tell(
            &this.upcast(),
            peer_id,
            5,
            vdict! {"text"=>&text,"notice"=>true}.to_variant(),
        );
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        tell(&this.upcast(), peer_id, 6, wire.to_variant());
    }
}
