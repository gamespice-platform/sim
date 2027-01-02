//! Sequence tracking precedes local mutes. A muted line still accounts for its sequence.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod window;
use super::{
    chat_runtime::{self, GSSimChatMessage, KIND},
    moderation,
};
use crate::{game_frame::obj, stock::Stock};
use godot::classes::{Node, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "gs_chat_client.gd",
    &["apply_policy", "_self_muted", "unread"],
);
static MUTE: Stock = Stock::new("gs_chat_self_mute.gd", &["is_muted", "is_muted_line"]);
static HISTORY: Stock = Stock::new("gs_chat_history.gd", &["append"]);
thread_local! {
 static MESSAGE:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_chat/core/gs_chat_message.gd").ok();
}
fn lookup(name: &GString) -> i64 {
    KIND.iter()
        .position(|s| *name == *s)
        .map_or(-1, |i| i as i64)
}
fn decode(wire: &VarDictionary) -> Option<Obj> {
    if !wire.contains_key("m") {
        let keys = wire
            .keys_array()
            .iter_shared()
            .map(|key| key.stringify().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return moderation::fail(
            "parse",
            "Not a chat message: no text field.",
            &format!("keys: {keys}"),
        );
    }
    let name = wire
        .get("k")
        .map_or_else(|| GString::from("say"), |v| v.stringify());
    let kind = lookup(&name);
    if kind < 0 {
        return moderation::fail("parse", "Unknown chat message kind.", &name.to_string());
    }
    let mut message = MESSAGE.with(|factory| {
        factory
            .as_ref()?
            .clone()
            .call("new", &[])
            .try_to::<Obj>()
            .ok()
    })?;
    message.set("kind", &kind.to_variant());
    for (key, field) in [("n", "seq"), ("t", "sent_at")] {
        let n = wire.get(key).map_or(0, |v| {
            v.try_to::<i64>()
                .or_else(|_| v.try_to::<f64>().map(|n| n as i64))
                .unwrap_or_else(|_| v.stringify().to_int())
        });
        message.set(field, &n.to_variant());
    }
    let channel = wire
        .get("c")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    message.set("channel", &channel.to_variant());
    for (key, field) in [
        ("m", "text"),
        ("s", "sender_key"),
        ("d", "sender_name"),
        ("w", "target_key"),
    ] {
        if let Some(value) = wire.get(key) {
            message.set(field, &value.stringify().to_variant())
        }
    }
    if let Some(meta) = wire
        .get("x")
        .and_then(|value| value.try_to::<VarDictionary>().ok())
    {
        message.set("meta", &meta.duplicate_deep().to_variant())
    }
    moderation::success(message.to_variant())
}
#[godot_api(secondary)]
impl GSSimChatMessage {
    #[func(gd_self)]
    fn is_from_server(this: Gd<Self>) -> bool {
        matches!(this.upcast::<Object>().get("kind").to::<i64>(), 3..=6)
    }
    #[func(gd_self)]
    fn kind_name(this: Gd<Self>) -> GString {
        let index = this.upcast::<Object>().get("kind").to::<i64>();
        GString::from(KIND.get(index as usize).copied().unwrap_or_default())
    }
    #[func]
    fn kind_from_name(name: GString) -> i64 {
        lookup(&name)
    }
    #[func]
    fn from_dictionary(data: VarDictionary) -> Option<Obj> {
        decode(&data)
    }
    #[func(gd_self)]
    fn describe(this: Gd<Self>) -> GString {
        let message = this.upcast::<Object>();
        let name = message.get("sender_name").stringify();
        let text = message.get("text").stringify();
        GString::from(&match message.get("kind").to::<i64>() {
            1 => format!("* {name} {text}"),
            2 => format!("{name} whispers: {text}"),
            3 | 6 => text.to_string(),
            4 => format!("{name} joined"),
            5 => format!("{name} left"),
            _ => format!("{name}: {text}"),
        })
    }
}
fn policy(client: &mut Obj, wire: &VarDictionary) {
    let told = [("emoji", "emoji_allowed"), ("links", "links_allowed")].map(|(name, key)| {
        wire.get(name)
            .unwrap_or_else(|| client.get(key))
            .booleanize()
    });
    let held = ["emoji_allowed", "links_allowed"].map(|key| client.get(key).booleanize());
    if told == held {
        return;
    }
    client.set("emoji_allowed", &told[0].to_variant());
    client.set("links_allowed", &told[1].to_variant());
    if let Some(mut rules) = obj(client, "rules") {
        rules.set("allow_emoji", &told[0].to_variant());
        rules.set("allow_links", &told[1].to_variant());
    }
    client.emit_signal("policy_changed", &[]);
}
fn muted(client: &mut Obj, message: &Obj) -> bool {
    if CLIENT.own(client) & 2 != 0 {
        return client.call("_self_muted", vslice![*message]).booleanize();
    }
    let name = message.get("sender_name").stringify();
    if !client.get("use_self_mute").booleanize()
        || message.get("kind").to::<i64>() >= 3
        || name.is_empty()
    {
        return false;
    }
    let source = obj(client, "self_mute").or_else(|| {
        let source = super::content::platform::service("gs_self_mute")?;
        client.set("self_mute", &source.to_variant());
        Some(source)
    });
    let Some(mut source) = source else {
        return false;
    };
    let sender = message.get("sender_key").stringify();
    if MUTE.extends(&source) && MUTE.own(&source) == 0 {
        return chat_runtime::is_muted(&source, &name, &sender);
    }
    source.has_method("is_muted") && source.call("is_muted", vslice![name, sender]).booleanize()
}
fn unread(client: &Obj, key: &StringName) -> i64 {
    client
        .get("_unread")
        .to::<VarDictionary>()
        .get(key)
        .map_or(0, |v| v.to())
}
fn insert(client: &mut Obj, message: Obj, backlog: bool) -> bool {
    let seq = message.get("seq").to::<i64>();
    let last = client.get("_last_seq").to::<i64>();
    if !backlog && seq > 0 && seq <= last {
        return false;
    }
    if !backlog && last > 0 && seq > last + 1 {
        client.call(
            "_log_incoming",
            vslice![
                "debug",
                "chat sequence gap",
                vdict! {"from"=>last+1,"to"=>seq}
            ],
        );
        client.emit_signal("gap_detected", vslice![last + 1, seq]);
    }
    if seq > last {
        client.set("_last_seq", &seq.to_variant())
    }
    if muted(client, &message) {
        return false;
    }
    let channel = message.get("channel").to::<StringName>();
    if let Some(mut history) = obj(client, "history") {
        if HISTORY.own(&history) != 0 {
            history.call("append", vslice![message]);
        } else {
            chat_runtime::append(&history, message.clone())
        }
    }
    if !backlog && client.get("active_channel") != channel.to_variant() {
        let n = if CLIENT.own(client) & 4 != 0 {
            client.call("unread", vslice![channel]).to::<i64>()
        } else {
            unread(client, &channel)
        } + 1;
        client.get("_unread").to::<VarDictionary>().set(&channel, n);
        client.emit_signal("unread_changed", vslice![channel, n]);
    }
    client.emit_signal("message_received", vslice![message, channel]);
    true
}
pub(super) fn read(client: &mut Obj, wire: VarDictionary, backlog: bool) -> Option<(Obj, bool)> {
    if wire.contains_key("p") && !wire.contains_key("m") {
        if CLIENT.own(client) & 1 != 0 {
            client.call("apply_policy", vslice![wire]);
        } else {
            policy(client, &wire)
        }
        return Some((moderation::success(client.to_variant())?, false));
    }
    let result = decode(&wire)?;
    if !result.get("ok").booleanize() {
        if !backlog {
            let why = obj(&result, "error")
                .map(|e| e.get("message"))
                .unwrap_or_default();
            client.call(
                "_log_incoming",
                vslice![
                    "warn",
                    "a chat line from the server could not be read",
                    vdict! {"why"=>&why}
                ],
            );
        }
        return Some((result, false));
    }
    let message = obj(&result, "_value")?;
    let filed = insert(client, message, backlog);
    Some((result, filed))
}
fn mark(client: &mut Obj, key: &StringName) {
    if unread(client, key) == 0 {
        return;
    }
    client.get("_unread").to::<VarDictionary>().set(key, 0i64);
    client.emit_signal("unread_changed", vslice![*key, 0i64]);
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimChatClient {
    base: Base<Node>,
}
#[godot_api]
impl GSSimChatClient {
    #[func(gd_self)]
    fn apply_policy(this: Gd<Self>, wire: VarDictionary) {
        policy(&mut this.upcast(), &wire)
    }
    #[func]
    fn is_policy(wire: VarDictionary) -> bool {
        wire.contains_key("p") && !wire.contains_key("m")
    }
    #[func(gd_self)]
    fn receive(this: Gd<Self>, wire: VarDictionary) -> Option<Obj> {
        let mut client = this.upcast::<Object>();
        if !client.get("_started").booleanize() {
            client.call("start", &[]);
        }
        read(&mut client, wire, false).map(|v| v.0)
    }
    #[func(gd_self)]
    fn receive_backlog(this: Gd<Self>, lines: godot::builtin::AnyArray) -> i64 {
        let mut client = this.upcast::<Object>();
        let mut filed = 0i64;
        let mut unreadable = 0i64;
        for row in lines.iter_shared() {
            let Some((result, placed)) = row
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|wire| read(&mut client, wire, true))
            else {
                unreadable += 1;
                continue;
            };
            if !result.get("ok").booleanize() {
                unreadable += 1
            }
            if placed {
                filed += 1
            }
        }
        if unreadable > 0 {
            client.call(
                "_log_incoming",
                vslice![
                    "warn",
                    "some backlog chat lines could not be read",
                    vdict! {"unreadable"=>unreadable,"filed"=>filed}
                ],
            );
        }
        filed
    }
    #[func(gd_self)]
    fn _self_muted(this: Gd<Self>, message: Obj) -> bool {
        let _entered = crate::stock::entered(&this, "_self_muted");
        muted(&mut this.upcast(), &message)
    }
    #[func(gd_self)]
    fn unread(this: Gd<Self>, channel_id: StringName) -> i64 {
        unread(&this.upcast(), &channel_id)
    }
    #[func(gd_self)]
    fn total_unread(this: Gd<Self>) -> i64 {
        this.upcast::<Object>()
            .get("_unread")
            .to::<VarDictionary>()
            .values_array()
            .iter_shared()
            .map(|n| n.to::<i64>())
            .sum()
    }
    #[func(gd_self)]
    fn mark_read(this: Gd<Self>, channel_id: StringName) {
        mark(&mut this.upcast(), &channel_id)
    }
    #[func(gd_self)]
    fn set_active_channel(this: Gd<Self>, channel_id: StringName) {
        let mut client = this.upcast::<Object>();
        client.set("active_channel", &channel_id.to_variant());
        mark(&mut client, &channel_id)
    }
}
