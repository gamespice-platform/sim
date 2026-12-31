//! GameSpice Chat's bounded history, message copies and local mute matching.
//! The history indexes share the message object but callers get deep copies.
use crate::{any_dict::element, stock::Stock};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::WeakRef;
use godot::prelude::*;
type Obj = Gd<Object>;
static LINE: Stock = Stock::new(
    "gs_chat_message.gd",
    &["duplicate_message", "to_dictionary"],
);
static HISTORY: Stock = Stock::new(
    "gs_chat_history.gd",
    &["append", "limit_for", "_trim_channel", "_trim_total"],
);
static MUTE: Stock = Stock::new(
    "gs_chat_self_mute.gd",
    &[
        "_row_muted",
        "_apply_voice",
        "_apply_voices",
        "save_list",
        "_row_for",
        "_name_muted",
    ],
);
const KIND: [&str; 7] = [
    "say", "action", "whisper", "system", "join", "leave", "admin",
];
fn duplicate(message: &Obj) -> Option<Obj> {
    if LINE.own(message) & 1 != 0 {
        return message.clone().call("duplicate_message", &[]).try_to().ok();
    }
    let mut out = message
        .get_script()?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    for key in [
        "seq",
        "sent_at",
        "channel",
        "kind",
        "sender_key",
        "sender_peer",
        "sender_name",
        "text",
        "target_key",
        "target_peer",
    ] {
        out.set(key, &message.get(key));
    }
    out.set(
        "meta",
        &message.get("meta").call("duplicate", &[true.to_variant()]),
    );
    Some(out)
}
pub(crate) fn wire(message: &Obj) -> VarDictionary {
    if LINE.own(message) & 2 != 0 {
        return message.clone().call("to_dictionary", &[]).to();
    }
    let index = message.get("kind").to::<i64>();
    let mut data = VarDictionary::new();
    data.set("n", message.get("seq"));
    data.set("t", message.get("sent_at"));
    data.set("c", message.get("channel").stringify());
    data.set("k", KIND.get(index as usize).copied().unwrap_or("say"));
    data.set("m", message.get("text"));
    for (name, key) in [
        ("sender_key", "s"),
        ("sender_name", "d"),
        ("target_key", "w"),
    ] {
        let value = message.get(name);
        if !value.stringify().is_empty() {
            data.set(key, value);
        }
    }
    let meta = message.get("meta");
    if meta.booleanize() {
        data.set("x", meta.call("duplicate", &[true.to_variant()]));
    }
    data
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimChatMessage {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimChatMessage {
    #[func(gd_self)]
    fn to_dictionary(this: Gd<Self>) -> VarDictionary {
        wire(&this.upcast())
    }
    #[func(gd_self)]
    fn duplicate_message(this: Gd<Self>) -> Option<Obj> {
        duplicate(&this.upcast())
    }
}
fn limit(history: &Obj, channel: &StringName) -> i64 {
    if HISTORY.own(history) & 2 != 0 {
        return history
            .clone()
            .call("limit_for", &[channel.to_variant()])
            .to();
    }
    history
        .get("limits")
        .to::<AnyDictionary>()
        .get(channel)
        .map_or(200, |v| v.to::<i64>())
}
fn bucket(history: &Obj, channel: &StringName) -> Option<Variant> {
    history
        .get("_by_channel")
        .to::<AnyDictionary>()
        .get(channel)
}
fn drop_from(list: &mut Variant, message: &Variant) {
    let Some(at) = list
        .to::<AnyArray>()
        .iter_shared()
        .position(|value| value == *message)
    else {
        return;
    };
    list.call("remove_at", &[(at as i64).to_variant()]);
}
fn trim(history: &Obj, channel: &StringName) {
    if HISTORY.own(history) & 4 != 0 {
        history
            .clone()
            .call("_trim_channel", &[channel.to_variant()]);
        return;
    }
    let Some(mut bucket) = bucket(history, channel) else {
        return;
    };
    let cap = limit(history, channel).max(0) as usize;
    let count = bucket.to::<AnyArray>().len();
    let mut order = history.get("_order");
    for _ in cap..count {
        let dropped = bucket.call("pop_front", &[]);
        drop_from(&mut order, &dropped);
    }
}
fn trim_total(history: &Obj) {
    if HISTORY.own(history) & 8 != 0 {
        history.clone().call("_trim_total", &[]);
        return;
    }
    let cap = history.get("total_limit").to::<i64>();
    if cap <= 0 {
        return;
    }
    let mut order = history.get("_order");
    let count = order.to::<AnyArray>().len();
    for _ in cap as usize..count {
        let dropped = order.call("pop_front", &[]);
        if let Ok(line) = dropped.try_to::<Obj>()
            && let Some(mut channel) = bucket(history, &line.get("channel").to())
        {
            drop_from(&mut channel, &dropped);
        }
    }
}
fn append(history: &Obj, message: Obj) {
    if HISTORY.own(history) & 1 != 0 {
        history.clone().call("append", &[message.to_variant()]);
        return;
    }
    let channel = message.get("channel").to::<StringName>();
    if limit(history, &channel) <= 0 {
        return;
    }
    let mut order = history.get("_order");
    let mut bucket = bucket(history, &channel).unwrap_or_else(|| {
        let mut fresh = order.call("duplicate", &[]);
        fresh.call("clear", &[]);
        history
            .get("_by_channel")
            .call("set", &[channel.to_variant(), fresh.clone()]);
        fresh
    });
    let line = message.to_variant();
    bucket.call("append", std::slice::from_ref(&line));
    order.call("append", &[line]);
    trim(history, &channel);
    trim_total(history);
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimChatHistory {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimChatHistory {
    #[func(gd_self)]
    fn set_limit(this: Gd<Self>, channel: StringName, limit: i64) {
        let history = this.upcast::<Object>();
        history
            .get("limits")
            .call("set", &[channel.to_variant(), limit.max(0).to_variant()]);
        trim(&history, &channel);
    }
    #[func(gd_self)]
    fn limit_for(this: Gd<Self>, channel: StringName) -> i64 {
        limit(&this.upcast(), &channel)
    }
    #[func(gd_self)]
    fn append(this: Gd<Self>, message: Obj) {
        append(&this.upcast(), message);
    }
    #[func(gd_self)]
    fn append_copy(this: Gd<Self>, message: Obj) {
        if let Some(copy) = duplicate(&message) {
            append(&this.upcast(), copy);
        }
    }
    #[func(gd_self)]
    fn _trim_channel(this: Gd<Self>, channel: StringName) {
        trim(&this.upcast(), &channel);
    }
    #[func(gd_self)]
    fn _trim_total(this: Gd<Self>) {
        trim_total(&this.upcast());
    }
}
fn name(row: &VarDictionary, key: &str) -> GString {
    row.get(key)
        .map(|value| value.stringify())
        .unwrap_or_default()
}
fn number(row: &VarDictionary, key: &str) -> i64 {
    row.get(key)
        .and_then(|value| value.try_to_relaxed::<i64>().ok())
        .unwrap_or_default()
}
fn roster(host: &Obj) -> AnyArray {
    host.get("roster").to()
}
fn entries(host: &Obj) -> AnyArray {
    host.get("entries").to()
}
fn row_for(host: &Obj, sender: &GString, who: &GString) -> VarDictionary {
    if MUTE.own(host) & 16 != 0 {
        return host
            .clone()
            .call("_row_for", &[sender.to_variant(), who.to_variant()])
            .to();
    }
    let rows = roster(host);
    if let Ok(id) = sender.to_string().parse::<i64>() {
        for v in rows.iter_shared() {
            let row = element(&v);
            if number(&row, "id") == id && (who.is_empty() || name(&row, "name") == *who) {
                return row;
            }
        }
    }
    if !who.is_empty() {
        for v in rows.iter_shared() {
            let row = element(&v);
            if name(&row, "name") == *who {
                return row;
            }
        }
    }
    VarDictionary::new()
}
fn muted(host: &Obj, row: &VarDictionary) -> bool {
    if MUTE.own(host) & 1 != 0 {
        return host
            .clone()
            .call("_row_muted", &[row.to_variant()])
            .booleanize();
    }
    let key = name(row, "key");
    let who = name(row, "name");
    entries(host).iter_shared().any(|v| {
        let entry = element(&v);
        let other = name(&entry, "key");
        (!key.is_empty() && key == other)
            || (name(&entry, "name") == who && (other.is_empty() || key.is_empty()))
    })
}
fn name_muted(host: &Obj, who: &GString) -> bool {
    if MUTE.own(host) & 32 != 0 {
        return host
            .clone()
            .call("_name_muted", &[who.to_variant()])
            .booleanize();
    }
    !who.is_empty()
        && entries(host)
            .iter_shared()
            .any(|v| name(&element(&v), "name") == *who)
}
fn is_muted(host: &Obj, who: &GString, sender: &GString) -> bool {
    if entries(host).is_empty() {
        return false;
    }
    let row = row_for(host, sender, who);
    if row.is_empty() {
        name_muted(host, who)
    } else {
        muted(host, &row)
    }
}
fn peers(host: &Obj) -> PackedInt32Array {
    let mut out = PackedInt32Array::new();
    if entries(host).is_empty() {
        return out;
    }
    for raw in roster(host).iter_shared() {
        let row = element(&raw);
        let peer = number(&row, "peer");
        if peer != 0 && muted(host, &row) {
            out.push(peer as i32);
        }
    }
    out
}
fn local_mute(manager: &mut Obj, peer: i64, on: bool) {
    static VOICE: Stock = Stock::new("gs_voice_manager.gd", &["set_local_mute"]);
    if !VOICE.extends(manager) || VOICE.own(manager) != 0 {
        manager.call("set_local_mute", &[peer.to_variant(), on.to_variant()]);
        return;
    }
    let mut muted = manager.get("local_mutes");
    if !on {
        muted.call("erase", &[peer.to_variant()]);
        return;
    }
    muted.call("set", &[peer.to_variant(), true.to_variant()]);
    if let Some(speaker) = manager.get("_speakers").to::<AnyDictionary>().get(peer)
        && let Some(jitter) = element(&speaker)
            .get("jitter")
            .and_then(|v| v.try_to::<Obj>().ok())
    {
        if let Ok(mut native) = jitter
            .get("native")
            .try_to::<Gd<crate::voice_port::GSSimVoiceJitter>>()
        {
            native.bind_mut().reset();
        }
    }
}
fn apply(host: &Obj, mut manager: Obj, wanted: &VarDictionary) {
    if MUTE.own(host) & 2 != 0 {
        host.clone().call("_apply_voice", &[manager.to_variant()]);
        return;
    }
    let id = manager.instance_id().to_i64();
    let mut voices = host.get("_voice_muted").to::<VarDictionary>();
    let before = voices
        .get(id)
        .map_or_else(VarDictionary::new, |v| element(&v));
    for peer in before.keys_array().iter_shared() {
        if !wanted.contains_key(&peer) {
            local_mute(&mut manager, peer.to(), false);
        }
    }
    for peer in wanted.keys_array().iter_shared() {
        if !before.contains_key(&peer) {
            local_mute(&mut manager, peer.to(), true);
        }
    }
    voices.set(id, wanted.clone());
}
fn current(host: &Obj) -> VarDictionary {
    let mut wanted = VarDictionary::new();
    for &peer in peers(host).as_slice() {
        wanted.set(i64::from(peer), true);
    }
    wanted
}
fn apply_voices(host: &Obj) {
    if MUTE.own(host) & 4 != 0 {
        host.clone().call("_apply_voices", &[]);
        return;
    }
    let mut voices = host.get("_voices").to::<Array<Gd<WeakRef>>>();
    let wanted = current(host);
    for i in (0..voices.len()).rev() {
        let Some(manager) = voices
            .at(i)
            .get_ref()
            .try_to::<Obj>()
            .ok()
            .filter(Gd::is_instance_valid)
        else {
            voices.remove(i);
            continue;
        };
        apply(host, manager, &wanted);
    }
}
fn set_roster(mut host: Obj, rows: AnyArray, you: i64) {
    host.set("you", &you.to_variant());
    let mut roster = host.get("roster");
    roster.call("clear", &[]);
    for value in rows.iter_shared() {
        let Ok(row) = value.try_to::<AnyDictionary>() else {
            continue;
        };
        let row = crate::any_dict::read(row);
        let ready = vdict! {"id"=>number(&row,"id"),"name"=>name(&row,"name"),"key"=>name(&row,"key"),"peer"=>number(&row,"peer"),"bot"=>row.get("bot").is_some_and(|v|v.booleanize())};
        roster.call("append", &[ready.to_variant()]);
    }
    let mut learned = false;
    let roster = roster.to::<AnyArray>();
    for value in entries(&host).iter_shared() {
        let mut entry = element(&value);
        for raw in roster.iter_shared() {
            let row = element(&raw);
            let key = name(&entry, "key");
            let other = name(&row, "key");
            let who = name(&row, "name");
            if key.is_empty() && !other.is_empty() && name(&entry, "name") == who {
                entry.set("key", other);
                learned = true;
            } else if !key.is_empty() && key == other && name(&entry, "name") != who {
                entry.set("name", who);
                learned = true;
            }
        }
    }
    if learned {
        host.call("save_list", &[]);
        host.emit_signal("changed", &[]);
    }
    apply_voices(&host);
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimChatSelfMute {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimChatSelfMute {
    #[func(gd_self)]
    fn set_roster(this: Gd<Self>, rows: AnyArray, #[opt(default = 0)] your_id: i64) {
        set_roster(this.upcast(), rows, your_id);
    }
    #[func(gd_self)]
    fn is_muted(
        this: Gd<Self>,
        name: GString,
        #[opt(default=GString::new())] sender: GString,
    ) -> bool {
        is_muted(&this.upcast(), &name, &sender)
    }
    #[func(gd_self)]
    fn is_muted_line(this: Gd<Self>, wire: VarDictionary) -> bool {
        is_muted(&this.upcast(), &name(&wire, "d"), &name(&wire, "s"))
    }
    #[func(gd_self)]
    fn _row_for(this: Gd<Self>, sender: GString, name: GString) -> VarDictionary {
        row_for(&this.upcast(), &sender, &name)
    }
    #[func(gd_self)]
    fn _row_muted(this: Gd<Self>, row: VarDictionary) -> bool {
        muted(&this.upcast(), &row)
    }
    #[func(gd_self)]
    fn _name_muted(this: Gd<Self>, name: GString) -> bool {
        name_muted(&this.upcast(), &name)
    }
    #[func(gd_self)]
    fn _apply_voices(this: Gd<Self>) {
        apply_voices(&this.upcast());
    }
    #[func(gd_self)]
    fn _apply_voice(this: Gd<Self>, manager: Obj) {
        let host = this.upcast::<Object>();
        apply(&host, manager, &current(&host));
    }
    #[func(gd_self)]
    fn muted_peers(this: Gd<Self>) -> PackedInt32Array {
        peers(&this.upcast())
    }
}
