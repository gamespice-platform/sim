//! GameSpice Chat's bounded history, message copies and local mute matching.
//! The history indexes share the message object but callers get deep copies.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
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
        "refresh",
        "_watch_link",
        "_on_board",
        "set_roster",
    ],
);
pub(super) const KIND: [&str; 7] = [
    "say", "action", "whisper", "system", "join", "leave", "admin",
];
pub(super) fn duplicate(message: &Obj) -> Option<Obj> {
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
    data.set("n", &message.get("seq"));
    data.set("t", &message.get("sent_at"));
    data.set("c", &message.get("channel").stringify());
    data.set("k", KIND.get(index as usize).copied().unwrap_or("say"));
    data.set("m", &message.get("text"));
    for (name, key) in [
        ("sender_key", "s"),
        ("sender_name", "d"),
        ("target_key", "w"),
    ] {
        let value = message.get(name);
        if !value.stringify().is_empty() {
            data.set(key, &value);
        }
    }
    let meta = message.get("meta");
    if meta.booleanize() {
        data.set("x", &meta.call("duplicate", &[true.to_variant()]));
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
        let _entered = crate::stock::entered(&this, "to_dictionary");
        wire(&this.upcast())
    }
    #[func(gd_self)]
    fn duplicate_message(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "duplicate_message");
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
    let Some(bucket) = bucket(history, channel) else {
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
    let order = history.get("_order");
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
pub(super) fn append(history: &Obj, message: Obj) {
    if HISTORY.own(history) & 1 != 0 {
        history.clone().call("append", &[message.to_variant()]);
        return;
    }
    let channel = message.get("channel").to::<StringName>();
    if limit(history, &channel) <= 0 {
        return;
    }
    let order = history.get("_order");
    let bucket = bucket(history, &channel).unwrap_or_else(|| {
        let fresh = order.call("duplicate", &[]);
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
        let _entered = crate::stock::entered(&this, "limit_for");
        limit(&this.upcast(), &channel)
    }
    #[func(gd_self)]
    fn append(this: Gd<Self>, message: Obj) {
        let _entered = crate::stock::entered(&this, "append");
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
        let _entered = crate::stock::entered(&this, "_trim_channel");
        trim(&this.upcast(), &channel);
    }
    #[func(gd_self)]
    fn _trim_total(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_trim_total");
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
pub(super) fn is_muted(host: &Obj, who: &GString, sender: &GString) -> bool {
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
    crate::voice_port::manager::mute(manager, peer, on);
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
    voices.set(id, &wanted.clone());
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
    let roster = host.get("roster");
    roster.call("clear", &[]);
    for value in rows.iter_shared() {
        let Ok(row) = value.try_to::<AnyDictionary>() else {
            continue;
        };
        let row = crate::any_dict::read(row);
        let ready = vdict! {"id"=>number(&row,"id"),"name"=>&name(&row,"name"),"key"=>&name(&row,"key"),"peer"=>number(&row,"peer"),"bot"=>row.get("bot").is_some_and(|v|v.booleanize())};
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
                entry.set("key", &other);
                learned = true;
            } else if !key.is_empty() && key == other && name(&entry, "name") != who {
                entry.set("name", &who);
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
/// The bodies below answer for the stock class; whoever calls one asks for an override first, so
/// a script's `super` call never comes back to itself.
///
/// One scoreboard from the server: the rows and this client's own userid.
fn board(host: &Obj, snapshot: AnyDictionary) {
    let snapshot = crate::any_dict::read(snapshot);
    let rows = snapshot
        .get("players")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    let you = number(&snapshot, "you");
    if MUTE.own(host) & 512 != 0 {
        host.clone()
            .call("set_roster", &[rows.to_variant(), you.to_variant()]);
    } else {
        set_roster(host.clone(), rows, you);
    }
}
/// Connects to the client link, again whenever it is a different one. The shell's link
/// outlives every game; a game run alone publishes its own.
fn watch_link(host: &Obj) -> Option<Obj> {
    let mut host = host.clone();
    let mut link = host
        .get("link")
        .try_to::<Obj>()
        .ok()
        .or_else(|| super::content::platform::service("gs_client_link"))
        .filter(Gd::is_instance_valid)?;
    let before = host
        .get("_watched")
        .try_to::<Gd<WeakRef>>()
        .ok()
        .and_then(|held| held.get_ref().try_to::<Obj>().ok());
    if before.is_some_and(|old| old == link) {
        return Some(link);
    }
    host.set("_watched", &godot::global::weakref(&link.to_variant()));
    // A new game is a new set of peers to a server that kept everybody's session.
    for (signal, method) in [
        ("scoreboard_received", "_on_board"),
        ("spawned", "_on_rejoined"),
        ("game_changed", "_on_rejoined"),
    ] {
        let heard = Callable::from_object_method(&host, method);
        if link.has_signal(signal) && !link.is_connected(signal, &heard) {
            link.connect(signal, &heard);
        }
    }
    if let Ok(held) = link.get("scoreboard").try_to::<AnyDictionary>()
        && !held.is_empty()
    {
        if MUTE.own(&host) & 256 != 0 {
            host.call("_on_board", &[held.to_variant()]);
        } else {
            board(&host, held);
        }
    }
    Some(link)
}
/// Asks the server for one roster, if there is a server to ask.
fn refresh(host: &Obj) {
    let link = if MUTE.own(host) & 128 != 0 {
        host.clone().call("_watch_link", &[]).try_to::<Obj>().ok()
    } else {
        watch_link(host)
    };
    if let Some(mut link) = link
        && link.has_method("request_scoreboard")
    {
        link.call("request_scoreboard", &[]);
    }
}
/// One roster request, and the timer for the next.
fn poll(mut host: Obj) {
    let every = host.get("refresh_sec").to::<f64>();
    let tree = godot::classes::Engine::singleton()
        .get_main_loop()
        .and_then(|main| main.try_cast::<godot::classes::SceneTree>().ok());
    let Some(mut tree) = tree.filter(|_| every > 0.0) else {
        host.set("_ticking", &false.to_variant());
        return;
    };
    if MUTE.own(&host) & 64 != 0 {
        host.call("refresh", &[]);
    } else {
        refresh(&host);
    }
    let mut timer = tree.create_timer(every);
    timer.connect("timeout", &Callable::from_object_method(&host, "_tick"));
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
        #[opt(default=&GString::new())] sender: GString,
    ) -> bool {
        is_muted(&this.upcast(), &name, &sender)
    }
    #[func(gd_self)]
    fn is_muted_line(this: Gd<Self>, wire: VarDictionary) -> bool {
        is_muted(&this.upcast(), &name(&wire, "d"), &name(&wire, "s"))
    }
    #[func(gd_self)]
    fn _on_board(this: Gd<Self>, snapshot: AnyDictionary) {
        crate::calls::hit("GSSimChatSelfMute._on_board");
        board(&this.upcast(), snapshot);
    }
    #[func(gd_self)]
    fn _watch_link(this: Gd<Self>) -> Option<Obj> {
        crate::calls::hit("GSSimChatSelfMute._watch_link");
        watch_link(&this.upcast())
    }
    #[func(gd_self)]
    fn refresh(this: Gd<Self>) {
        crate::calls::hit("GSSimChatSelfMute.refresh");
        refresh(&this.upcast());
    }
    #[func(gd_self)]
    fn _tick(this: Gd<Self>) {
        crate::calls::hit("GSSimChatSelfMute._tick");
        poll(this.upcast());
    }
    #[func(gd_self)]
    fn _row_for(this: Gd<Self>, sender: GString, name: GString) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "_row_for");
        row_for(&this.upcast(), &sender, &name)
    }
    #[func(gd_self)]
    fn _row_muted(this: Gd<Self>, row: VarDictionary) -> bool {
        let _entered = crate::stock::entered(&this, "_row_muted");
        muted(&this.upcast(), &row)
    }
    #[func(gd_self)]
    fn _name_muted(this: Gd<Self>, name: GString) -> bool {
        let _entered = crate::stock::entered(&this, "_name_muted");
        name_muted(&this.upcast(), &name)
    }
    #[func(gd_self)]
    fn _apply_voices(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_apply_voices");
        apply_voices(&this.upcast());
    }
    #[func(gd_self)]
    fn _apply_voice(this: Gd<Self>, manager: Obj) {
        let _entered = crate::stock::entered(&this, "_apply_voice");
        let host = this.upcast::<Object>();
        apply(&host, manager, &current(&host));
    }
    #[func(gd_self)]
    fn muted_peers(this: Gd<Self>) -> PackedInt32Array {
        peers(&this.upcast())
    }
}
