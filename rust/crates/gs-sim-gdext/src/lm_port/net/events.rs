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
    let request = vdict! {"action"=>"say","channel"=>GString::from(channel),"text"=>text};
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
        held.call("append", &[varray![kind, data].to_variant()]);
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
        data.set(field, player.get(field));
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
        .get(bridge.get("local_key"))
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
                set.set(id.stringify(), true);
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
    if name.stringify() != "lookatme.event"
        || BRIDGE.own(&bridge) & 1 != 0
        || handler.method_name().is_none_or(|name| name != "_on_event")
    {
        return false;
    }
    let kind = m::int(&message, "kind");
    if !(4..=7).contains(&kind) {
        return false;
    }
    let (Some(game), Some(net)) = (m::held(&bridge, "game"), m::held(&bridge, "net")) else {
        return true;
    };
    if net.get("is_server").booleanize() {
        return true;
    }
    let data = read(&message.get("body").to());
    match kind {
        4 => apply(&mut bridge, &game, data),
        5 => {
            let signal = if data.get("notice").is_some_and(|v| v.booleanize()) {
                "notice_received"
            } else {
                "said"
            };
            bridge.emit_signal(
                signal,
                &[data
                    .get("text")
                    .unwrap_or_default()
                    .stringify()
                    .to_variant()],
            );
        }
        6 => {
            bridge.emit_signal("chat_received", &[data.to_variant()]);
        }
        7 => {
            bridge.emit_signal(
                "sound_received",
                &[StringName::from(&data.get("id").unwrap_or_default().stringify()).to_variant()],
            );
        }
        _ => {}
    }
    true
}
#[godot_api(secondary)]
impl GSSimLmBridge {
    #[func(gd_self)]
    fn _send_progress(this: Gd<Self>, key: StringName) {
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
        private(&this.upcast(), &key, 5, vdict! {"text"=>text}.to_variant());
    }
    #[func(gd_self)]
    fn _tell_key(this: Gd<Self>, key: StringName, kind: i64, data: VarDictionary) {
        private(&this.upcast(), &key, kind, data.to_variant());
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, data: VarDictionary) {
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
            vdict! {"text"=>text,"notice"=>true}.to_variant(),
        );
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        tell(&this.upcast(), peer_id, 6, wire.to_variant());
    }
}
