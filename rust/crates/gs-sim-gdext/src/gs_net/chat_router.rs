//! The router admits, filters, routes and records a line under the same channel rules.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod audience;
use super::{chat_filter, chat_runtime, moderation};
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::classes::{Node, Script, Time};
use godot::prelude::*;
type Obj = Gd<Object>;
pub(crate) static ROUTER: Stock = Stock::new(
    "gs_chat_router.gd",
    &[
        "submit",
        "channel",
        "default_channel",
        "_refuse",
        "_deliver_player_line",
        "_handle_command",
        "_dispatch",
        "_send",
        "is_gagged",
        "_is_duplicate",
        "_remember",
        "_next_seq",
        "_bounded",
        "forget",
    ],
);
static RULES: Stock = Stock::new("gs_chat_rules.gd", &["command_prefix_of"]);
static HISTORY: Stock = Stock::new("gs_chat_history.gd", &["append_copy"]);
thread_local! {
 static MESSAGE:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_chat/core/gs_chat_message.gd").ok();
}
fn field(owner: &Obj, key: &str) -> i64 {
    owner.get(key).try_to().unwrap_or_default()
}
fn table(owner: &Obj, key: &str) -> VarDictionary {
    owner.get(key).to()
}
fn callable(owner: &Obj, key: &str) -> Option<Callable> {
    owner
        .get(key)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}
fn callback(cb: &Callable, args: &[Variant]) -> Variant {
    if let Some(answer) = crate::voice_port::route::chat_callback(cb, args) {
        return answer;
    }
    cb.call(args)
}
fn channel(router: &mut Obj, id: &StringName) -> Option<Obj> {
    if ROUTER.own(router) & 2 != 0 {
        return router.call("channel", vslice![*id]).try_to().ok();
    }
    table(router, "_channels").get(id)?.try_to().ok()
}
fn default_channel(router: &mut Obj) -> StringName {
    if ROUTER.own(router) & 4 != 0 {
        return router.call("default_channel", &[]).to();
    }
    router
        .get("_order")
        .to::<Array<StringName>>()
        .get(0)
        .unwrap_or_default()
}
fn prefix(rules: &mut Obj, text: &GString) -> GString {
    if RULES.own(rules) & 1 != 0 {
        return rules.call("command_prefix_of", vslice![*text]).stringify();
    }
    let line = text.to_string();
    rules
        .get("command_prefixes")
        .to::<PackedStringArray>()
        .as_slice()
        .iter()
        .find(|s| !s.is_empty() && line.starts_with(&s.to_string()))
        .cloned()
        .unwrap_or_default()
}
fn bounded(router: &mut Obj, raw: &GString) -> GString {
    if ROUTER.own(router) & 4096 != 0 {
        return router.call("_bounded", vslice![*raw]).stringify();
    }
    let cap = obj(router, "rules").map_or(2048, |rules| {
        field(&rules, "max_length").saturating_mul(4).max(2048)
    }) as usize;
    GString::from(&raw.to_string().chars().take(cap).collect::<String>())
}
fn refuse(router: &mut Obj, peer: i64, code: &str, reason: &str, detail: &str) -> Option<Obj> {
    if ROUTER.own(router) & 8 != 0 {
        return router
            .call("_refuse", vslice![peer, code, reason, detail])
            .try_to()
            .ok();
    }
    router.call(
        "_log_chat_problem",
        vslice![
            "debug",
            "chat refused",
            vdict! {"peer"=>peer,"code"=>code,"reason"=>reason}
        ],
    );
    router.emit_signal("message_refused", vslice![peer, code, reason]);
    moderation::fail(code, reason, detail)
}
fn gag(router: &mut Obj, peer: i64) -> bool {
    if ROUTER.own(router) & 256 != 0 {
        return router.call("is_gagged", vslice![peer]).booleanize();
    }
    let service = router.get("mute_service").stringify();
    if let Some(mut source) = super::content::platform::service(&service.to_string()) {
        if let Some(answer) = moderation::muted(&mut source, peer, false) {
            return answer;
        }
        if source.has_method("is_chat_muted") {
            return source.call("is_chat_muted", vslice![peer]).booleanize();
        }
        if !router.get("_warned_about_mute_source").booleanize() {
            router.set("_warned_about_mute_source", &true.to_variant());
            router.call(
                "_log_chat_problem",
                vslice![
                    "warn",
                    "something is registered as a mute source but cannot answer is_chat_muted",
                    vdict! {"service"=>&service,"class"=>&source.get_class()}
                ],
            );
        }
    }
    callable(router, "gag_fn").is_some_and(|cb| callback(&cb, vslice![peer]).booleanize())
}
fn duplicate(router: &mut Obj, peer: i64, text: &GString, now: i64) -> bool {
    if ROUTER.own(router) & 512 != 0 {
        return router
            .call("_is_duplicate", vslice![peer, *text, now])
            .booleanize();
    }
    let Some(rules) = obj(router, "rules") else {
        return false;
    };
    let seconds = num(&rules, "duplicate_window_sec");
    if seconds <= 0. {
        return false;
    }
    let Some(entries) = table(router, "_recent_by_sender").get(peer) else {
        return false;
    };
    entries.to::<VarArray>().iter_shared().any(|value| {
        let row = value.to::<VarDictionary>();
        now - row.at("at").to::<i64>() <= (seconds * 1000.) as i64
            && row.at("text").stringify() == *text
    })
}
fn remember(router: &mut Obj, peer: i64, text: &GString, now: i64) {
    if ROUTER.own(router) & 1024 != 0 {
        router.call("_remember", vslice![peer, *text, now]);
        return;
    }
    let Some(rules) = obj(router, "rules") else {
        return;
    };
    if num(&rules, "duplicate_window_sec") <= 0. {
        return;
    }
    let mut rows = table(router, "_recent_by_sender");
    let mut list = rows
        .get(peer)
        .map(|v| v.to::<VarArray>())
        .unwrap_or_default();
    list.push(&vdict! {"text"=>text,"at"=>now}.to_variant());
    let depth = field(&rules, "duplicate_depth").max(0) as usize;
    while list.len() > depth {
        list.remove(0);
    }
    rows.set(peer, &list);
}
fn seq(router: &mut Obj) -> i64 {
    if ROUTER.own(router) & 2048 != 0 {
        return router.call("_next_seq", &[]).to();
    }
    let n = field(router, "_seq") + 1;
    router.set("_seq", &n.to_variant());
    n
}
fn send(
    router: &mut Obj,
    message: &Obj,
    recipients: PackedInt32Array,
    announce: bool,
) -> Option<Obj> {
    if ROUTER.own(router) & 128 != 0 {
        return router
            .call("_send", vslice![*message, recipients, announce])
            .try_to()
            .ok();
    }
    if let Some(cb) = callable(router, "send_fn") {
        callback(&cb, vslice![chat_runtime::wire(message), recipients]);
    } else {
        router.call(
            "_log_chat_problem",
            vslice![
                "warn",
                "a chat message was accepted with no send_fn to carry it",
                vdict! {"channel"=>&message.get("channel").stringify(),"seq"=>&message.get("seq")}
            ],
        );
    }
    if announce {
        router.emit_signal("message_accepted", vslice![*message, recipients]);
    }
    moderation::success(message.to_variant())
}
fn dispatch(
    router: &mut Obj,
    mut message: Obj,
    channel: &Obj,
    recipients: PackedInt32Array,
) -> Option<Obj> {
    if ROUTER.own(router) & 64 != 0 {
        return router
            .call("_dispatch", vslice![message, *channel, recipients])
            .try_to()
            .ok();
    }
    message.set("seq", &seq(router).to_variant());
    if field(&message, "sent_at") == 0 {
        message.set(
            "sent_at",
            &(Time::singleton().get_unix_time_from_system() as i64).to_variant(),
        )
    }
    if field(channel, "history_limit") > 0
        && let Some(mut history) = obj(router, "history")
    {
        if HISTORY.own(&history) != 0 {
            history.call("append_copy", vslice![message]);
        } else if let Some(copy) = chat_runtime::duplicate(&message) {
            chat_runtime::append(&history, copy)
        }
    }
    send(router, &message, recipients, true)
}
fn player(
    router: &mut Obj,
    peer: i64,
    channel: &Obj,
    raw: &GString,
    kind: i64,
    target: i64,
) -> Option<Obj> {
    if ROUTER.own(router) & 16 != 0 {
        return router
            .call(
                "_deliver_player_line",
                vslice![peer, *channel, *raw, kind, target],
            )
            .try_to()
            .ok();
    }
    if channel.get("admin_only").booleanize() && !audience::admin(router, peer) {
        return refuse(
            router,
            peer,
            "forbidden",
            "That channel is for administrators.",
            "",
        );
    }
    if !channel.get("ignores_gag").booleanize() && gag(router, peer) {
        return refuse(router, peer, "forbidden", "You are gagged.", "");
    }
    let rules = obj(router, "rules")?;
    let now = Time::singleton().get_ticks_msec() as i64;
    let mut silenced = table(router, "_silenced_until");
    let until = silenced.get(peer).map_or(0, |n| n.to::<i64>());
    if now < until {
        return refuse(
            router,
            peer,
            "rate_limited",
            &format!(
                "You are being quiet for another {} seconds.",
                (until - now + 999) / 1000
            ),
            "",
        );
    }
    let mut limiter = obj(router, "_limiter")?;
    let cost = num(channel, "rate_cost");
    if !charge(&mut limiter, peer, cost) {
        let penalty = num(&rules, "flood_penalty_sec");
        if penalty > 0. {
            silenced.set(peer, now + (penalty * 1000.) as i64)
        }
        return refuse(
            router,
            peer,
            "rate_limited",
            "You are talking too fast.",
            "",
        );
    }
    let text = match chat_filter::clean(raw, &rules) {
        Ok(text) => text,
        Err(reason) => return refuse(router, peer, "invalid", &reason, ""),
    };
    if duplicate(router, peer, &text, now) {
        return refuse(router, peer, "rate_limited", "You just said that.", "");
    }
    remember(router, peer, &text, now);
    let mut message = MESSAGE.with(|factory| {
        factory
            .as_ref()?
            .clone()
            .call("new", &[])
            .try_to::<Obj>()
            .ok()
    })?;
    message.set("kind", &kind.to_variant());
    message.set("channel", &channel.get("id"));
    message.set("text", &text.to_variant());
    message.set("sender_peer", &peer.to_variant());
    message.set("sender_key", &audience::key(router, peer).to_variant());
    message.set(
        "sender_name",
        &chat_filter::name(&audience::name(router, peer), 32).to_variant(),
    );
    message.set("target_peer", &target.to_variant());
    if target != 0 {
        message.set("target_key", &audience::key(router, target).to_variant())
    }
    let recipients = audience::recipients(router, &message, channel);
    dispatch(router, message, channel, recipients)
}
fn charge(limiter: &mut Obj, peer: i64, cost: f64) -> bool {
    crate::gs_combat::resolve::charge(limiter, peer, cost)
}
fn command(
    router: &mut Obj,
    peer: i64,
    channel_id: &StringName,
    raw: &GString,
    prefix: &GString,
) -> Option<Obj> {
    if ROUTER.own(router) & 32 != 0 {
        return router
            .call("_handle_command", vslice![peer, *channel_id, *raw, *prefix])
            .try_to()
            .ok();
    }
    let text = raw.to_string();
    let body = text
        .strip_prefix(&prefix.to_string())
        .unwrap_or(&text)
        .trim();
    let mut parts = body.split(' ').filter(|p| !p.is_empty());
    let Some(verb) = parts.next() else {
        return refuse(router, peer, "invalid", "That is not a command.", "");
    };
    let verb = verb.to_lowercase();
    let mut args = PackedStringArray::new();
    for arg in parts {
        args.push(arg)
    }
    if router.get("handle_me_command").booleanize() && verb == "me" {
        if args.is_empty() {
            return refuse(router, peer, "invalid", "Say what you are doing.", "");
        }
        let text = GString::from(
            &args
                .as_slice()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        let chan = channel(router, channel_id)?;
        return player(router, peer, &chan, &text, 1, 0);
    }
    let rules = obj(router, "rules")?;
    if num(&rules, "command_rate_per_second") > 0.
        && let Some(mut limiter) = obj(router, "_command_limiter")
        && !charge(&mut limiter, peer, 1.)
    {
        return refuse(
            router,
            peer,
            "rate_limited",
            "You are sending commands too fast.",
            "",
        );
    }
    router.set("_command_claimed", &false.to_variant());
    router.emit_signal("command_entered", vslice![peer, verb, args, *raw]);
    if !router.get("_command_claimed").booleanize()
        && rules.get("broadcast_unknown_commands").booleanize()
        && let Some(chan) = channel(router, channel_id)
    {
        return player(router, peer, &chan, raw, 0, 0);
    }
    moderation::success(Variant::nil())
}
pub(crate) fn submit(
    router: &mut Obj,
    peer: i64,
    mut channel_id: StringName,
    text: GString,
    kind: i64,
) -> Option<Obj> {
    if ROUTER.own(router) & 1 != 0 {
        return router
            .call("submit", vslice![peer, channel_id, text, kind])
            .try_to()
            .ok();
    }
    if !router.get("_started").booleanize() {
        let result = router.call("start", &[]).try_to::<Obj>().ok()?;
        if !result.get("ok").booleanize() {
            return Some(result);
        }
    }
    if channel_id.is_empty() {
        channel_id = default_channel(router)
    }
    let Some(chan) = channel(router, &channel_id) else {
        return refuse(
            router,
            peer,
            "state",
            "No such chat channel.",
            &channel_id.to_string(),
        );
    };
    if chan.get("server_only").booleanize() {
        return refuse(
            router,
            peer,
            "forbidden",
            "That channel is not open to players.",
            &channel_id.to_string(),
        );
    }
    let raw = GString::from(bounded(router, &text).to_string().trim());
    if raw.is_empty() {
        return refuse(router, peer, "invalid", "The message is empty.", "");
    }
    let pref = prefix(&mut obj(router, "rules")?, &raw);
    if !pref.is_empty() {
        return command(router, peer, &channel_id, &raw, &pref);
    }
    player(router, peer, &chan, &raw, kind, 0)
}
pub(crate) fn forget(router: &mut Obj, peer: i64) {
    if ROUTER.own(router) & 8192 != 0 {
        router.call("forget", vslice![peer]);
        return;
    }
    for key in ["_recent_by_sender", "_silenced_until"] {
        table(router, key).remove(peer);
    }
    for key in ["_limiter", "_command_limiter"] {
        if let Some(limit) = obj(router, key) {
            table(&limit, "_buckets").remove(peer);
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimChatRouter {
    base: Base<Node>,
}
#[godot_api]
impl GSSimChatRouter {
    #[func(gd_self)]
    fn channel(this: Gd<Self>, id: StringName) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "channel");
        channel(&mut this.upcast(), &id)
    }
    #[func(gd_self)]
    fn has_channel(this: Gd<Self>, id: StringName) -> bool {
        table(&this.upcast(), "_channels").contains_key(&id)
    }
    #[func(gd_self)]
    fn default_channel(this: Gd<Self>) -> StringName {
        let _entered = crate::stock::entered(&this, "default_channel");
        default_channel(&mut this.upcast())
    }
    #[func(gd_self)]
    fn is_command(this: Gd<Self>, text: GString) -> bool {
        obj(&this.upcast(), "rules").is_some_and(|mut rules| {
            !prefix(&mut rules, &GString::from(text.to_string().trim())).is_empty()
        })
    }
    #[func(gd_self)]
    fn submit(
        this: Gd<Self>,
        peer: i64,
        channel_id: StringName,
        text: GString,
        #[opt(default = 0)] kind: i64,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "submit");
        submit(&mut this.upcast(), peer, channel_id, text, kind)
    }
    #[func(gd_self)]
    fn submit_action(
        this: Gd<Self>,
        peer: i64,
        channel_id: StringName,
        text: GString,
    ) -> Option<Obj> {
        submit(&mut this.upcast(), peer, channel_id, text, 1)
    }
    #[func(gd_self)]
    fn whisper(
        this: Gd<Self>,
        peer: i64,
        target_peer: i64,
        text: GString,
        #[opt(default=&StringName::from("whisper"))] channel_id: StringName,
    ) -> Option<Obj> {
        let mut router = this.upcast::<Object>();
        let Some(chan) = channel(&mut router, &channel_id).filter(|chan| field(chan, "scope") == 3)
        else {
            return refuse(
                &mut router,
                peer,
                "state",
                "This server has no whisper channel.",
                &channel_id.to_string(),
            );
        };
        if target_peer == peer {
            return refuse(
                &mut router,
                peer,
                "invalid",
                "You cannot whisper to yourself.",
                "",
            );
        }
        let text = GString::from(bounded(&mut router, &text).to_string().trim());
        player(&mut router, peer, &chan, &text, 2, target_peer)
    }
    #[func(gd_self)]
    fn _bounded(this: Gd<Self>, text: GString) -> GString {
        let _entered = crate::stock::entered(&this, "_bounded");
        bounded(&mut this.upcast(), &text)
    }
    #[func(gd_self)]
    fn _deliver_player_line(
        this: Gd<Self>,
        peer: i64,
        chan: Obj,
        raw: GString,
        kind: i64,
        #[opt(default = 0)] target_peer: i64,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_deliver_player_line");
        player(&mut this.upcast(), peer, &chan, &raw, kind, target_peer)
    }
    #[func(gd_self)]
    fn _handle_command(
        this: Gd<Self>,
        peer: i64,
        channel_id: StringName,
        raw: GString,
        prefix: GString,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_handle_command");
        command(&mut this.upcast(), peer, &channel_id, &raw, &prefix)
    }
    #[func(gd_self)]
    fn _dispatch(
        this: Gd<Self>,
        message: Obj,
        chan: Obj,
        recipients: PackedInt32Array,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_dispatch");
        dispatch(&mut this.upcast(), message, &chan, recipients)
    }
    #[func(gd_self)]
    fn _send(
        this: Gd<Self>,
        message: Obj,
        recipients: PackedInt32Array,
        announce_it: bool,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_send");
        send(&mut this.upcast(), &message, recipients, announce_it)
    }
    #[func(gd_self)]
    fn _refuse(
        this: Gd<Self>,
        peer: i64,
        code: GString,
        reason: GString,
        #[opt(default=&GString::new())] detail: GString,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_refuse");
        refuse(
            &mut this.upcast(),
            peer,
            &code.to_string(),
            &reason.to_string(),
            &detail.to_string(),
        )
    }
    #[func(gd_self)]
    fn recipients_for(this: Gd<Self>, message: Obj) -> PackedInt32Array {
        let mut router = this.upcast::<Object>();
        let Some(chan) = channel(&mut router, &message.get("channel").to()) else {
            return PackedInt32Array::new();
        };
        audience::recipients(&mut router, &message, &chan)
    }
    #[func(gd_self)]
    fn is_gagged(this: Gd<Self>, peer: i64) -> bool {
        let _entered = crate::stock::entered(&this, "is_gagged");
        gag(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _is_duplicate(this: Gd<Self>, peer: i64, text: GString, now: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_is_duplicate");
        duplicate(&mut this.upcast(), peer, &text, now)
    }
    #[func(gd_self)]
    fn _remember(this: Gd<Self>, peer: i64, text: GString, now: i64) {
        let _entered = crate::stock::entered(&this, "_remember");
        remember(&mut this.upcast(), peer, &text, now)
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, peer: i64) {
        let _entered = crate::stock::entered(&this, "forget");
        forget(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _next_seq(this: Gd<Self>) -> i64 {
        let _entered = crate::stock::entered(&this, "_next_seq");
        seq(&mut this.upcast())
    }
}
