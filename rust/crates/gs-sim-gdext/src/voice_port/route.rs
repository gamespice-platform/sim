//! Shared voice transport. Host-supplied callbacks remain valid for custom games.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
#[path = "chat.rs"]
mod chat;
use crate::stock::Stock;
pub(crate) use chat::chat_callback;
use godot::classes::Node;
type Obj = Gd<Object>;
static ROUTER: Stock = Stock::new("gs_voice_router.gd", &["relay", "is_muted"]);
pub(super) static SERVICES: Stock = Stock::new(
    "gs_game_services.gd",
    &[
        "_send_voice",
        "relay_voice",
        "_position_of",
        "_can_hear",
        "_team_of",
    ],
);
static CHAT: Stock = Stock::new("gs_game_chat_client.gd", &["_send_voice_frame"]);
fn field(o: &Obj, key: &str) -> Option<Obj> {
    object(&o.get(key))
}
fn stock(hook: &Stock, owner: &Obj, mask: u32) -> bool {
    hook.extends(owner) && hook.own(owner) & mask == 0
}
fn handler(callback: &Callable, method: &str, hook: &Stock, mask: u32) -> Option<Obj> {
    if callback.method_name().is_none_or(|m| m != method) {
        return None;
    }
    callback.object().filter(|owner| stock(hook, owner, mask))
}
fn mute_check(router: &Obj, peer: i64) -> bool {
    if let Some(registry) = field(router, "_registry_script") {
        let mut sources = registry.get("_services").to::<VarDictionary>();
        let key = StringName::from("gs_mute_source");
        let source = if let Some(value) = sources.get(&key) {
            let source = object(&value);
            if source.is_none() {
                sources.remove(&key);
            }
            source
        } else {
            None
        };
        if let Some(mut source) = source
            && source.has_method("is_voice_muted")
        {
            if let Some(answer) = crate::gs_net::moderation::muted(&mut source, peer, true) {
                return answer;
            }
            return source.call("is_voice_muted", vslice![peer]).booleanize();
        }
    }
    manager::has(router, "_muted", peer)
}
pub(super) fn muted(router: &mut Obj, peer: i64) -> bool {
    if stock(&ROUTER, router, 2) {
        mute_check(router, peer)
    } else {
        router.call("is_muted", &[peer.to_variant()]).booleanize()
    }
}
fn relay_packet(router: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    if let Ok(native) = router.get("_native").try_to::<Gd<GSSimVoiceRouter>>() {
        native.bind().relay_packet(router.clone(), peer, payload)
    } else if let Some(mut result) = field(router, "_result_script") {
        result.call("success", &[0.to_variant()])
    } else {
        Variant::nil()
    }
}
pub(crate) fn relay(router: &mut Obj, peer: i64, payload: PackedByteArray) {
    if stock(&ROUTER, router, 1) {
        relay_packet(router, peer, payload);
    } else {
        router.call("relay", &[peer.to_variant(), payload.to_variant()]);
    }
}
fn relay_service(services: &Obj, peer: i64, payload: PackedByteArray) {
    if let Some(mut router) = field(services, "voice") {
        relay(&mut router, peer, payload);
    }
}
pub(crate) fn incoming(callback: &Callable, peer: i64, payload: PackedByteArray) {
    if let Some(service) = handler(callback, "relay_voice", &SERVICES, 2)
        .or_else(|| game::service(callback, "relay_voice"))
    {
        relay_service(&service, peer, payload);
    } else if let Some(router) = handler(callback, "relay", &ROUTER, 1) {
        relay_packet(&router, peer, payload);
    } else {
        callback.call(&[peer.to_variant(), payload.to_variant()]);
    }
}
pub(crate) fn listen(callback: &Callable, payload: PackedByteArray) {
    if let Some(client) = game::client(callback, "receive") {
        game::receive(&client, payload);
    } else if let Some(mut voice) = handler(callback, "receive", &manager::MANAGER, 16) {
        manager::receive(&mut voice, payload);
    } else {
        callback.call(&[payload.to_variant()]);
    }
}
pub(super) fn position(callback: &Callable, peer: i64) -> Variant {
    if let Some(host) = game::service(callback, "_position_of")
        .or_else(|| game::service(callback, "_voice_position"))
    {
        return game::position(&host, peer).to_variant();
    }
    if let Some(host) = handler(callback, "_position_of", &SERVICES, 4) {
        return game::position(&host, peer).to_variant();
    }
    callback.call(&[peer.to_variant()])
}
pub(super) fn can_hear(callback: &Callable, args: &[Variant]) -> bool {
    handler(callback, "_can_hear", &SERVICES, 8).is_some() || callback.call(args).booleanize()
}
pub(super) fn deliver(services: &Obj, peer: i64, payload: PackedByteArray) {
    if let Some(mut link) = field(services, "link")
        && link.has_method("send_voice")
    {
        #[cfg(feature = "net_core")]
        {
            crate::gs_net::game_link::send(
                &mut link,
                crate::gs_net::game_link::Route::Voice,
                peer,
                payload,
            );
        }
        #[cfg(not(feature = "net_core"))]
        {
            link.call("send_voice", &[peer.to_variant(), payload.to_variant()]);
        }
    }
}
pub(super) fn send(callback: &Callable, peer: i64, payload: PackedByteArray) {
    if let Some(service) = game::service(callback, "_send_voice") {
        game::deliver(&service, peer, payload);
    } else if let Some(service) = handler(callback, "_send_voice", &SERVICES, 1) {
        deliver(&service, peer, payload);
    } else {
        callback.call(&[peer.to_variant(), payload.to_variant()]);
    }
}
pub(crate) fn talk(chat: &mut Obj, held: bool) {
    chat.set("_talking", &held.to_variant());
    let Some(mut voice) = field(chat, "voice") else {
        return;
    };
    if !voice.has_method("update_talk") {
        manager::talk(&mut voice, held);
        return;
    }
    let started = manager::update(&mut voice, held);
    if held
        && let Some(result) = object(&started)
        && !result.get("ok").booleanize()
        && let Some(error) = field(&result, "error")
        && let Some(mut log) = field(chat, "_log_script")
    {
        log.call(
            "info",
            &[
                "game.chat".to_variant(),
                "no microphone on this machine".to_variant(),
                vdict! {"why"=>&error.get("message")}.to_variant(),
            ],
        );
    }
}
pub(crate) fn capture_frame(chat: &Obj, bytes: PackedByteArray) {
    let Some(mut bridge) = field(chat, "bridge") else {
        return;
    };
    let Ok(method) = chat.get("voice_method").try_to_relaxed::<StringName>() else {
        return;
    };
    if !bridge.has_method(&method) {
        return;
    }
    #[cfg(feature = "net_core")]
    if crate::gs_net::game_io::voice_frame(&bridge, &method, &bytes) {
        return;
    }
    bridge.call(&method, &[bytes.to_variant()]);
}
pub(super) fn capture(callback: &Callable, bytes: PackedByteArray) {
    if let Some(client) = game::client(callback, "_send_frame") {
        game::send(&client, bytes);
    } else if let Some(client) = game::client(callback, "_send") {
        game::forward(&client, bytes);
    } else if let Some(chat) = handler(callback, "_send_voice_frame", &CHAT, 1) {
        capture_frame(&chat, bytes);
    } else {
        callback.call(&[bytes.to_variant()]);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimVoiceRelayNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimVoiceRelayNode {
    #[func(gd_self)]
    fn relay(this: Gd<Self>, from_peer: i64, bytes: PackedByteArray) -> Variant {
        relay_packet(&this.upcast(), from_peer, bytes)
    }
    #[func(gd_self)]
    fn is_muted(this: Gd<Self>, speaker: i64) -> bool {
        mute_check(&this.upcast(), speaker)
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimGameServices {
    base: Base<Node>,
}
#[godot_api]
impl GSSimGameServices {
    #[func(gd_self)]
    fn _subject_for_peer(this: Gd<Self>, peer_id: i64) -> GString {
        crate::gs_net::moderation::subject_key(&this.upcast(), peer_id).unwrap_or_default()
    }
    #[func(gd_self)]
    fn _send_voice(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        game::deliver(&this.upcast(), peer_id, payload);
    }
    #[func(gd_self)]
    fn relay_voice(this: Gd<Self>, speaker_peer: i64, bytes: PackedByteArray) {
        relay_service(&this.upcast(), speaker_peer, bytes);
    }
}
