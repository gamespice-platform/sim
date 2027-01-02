//! A submitted line is filtered, charged, offered to pre-hooks, and routed to the eligible peers.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, events, packets, packets::GSSimServerClientLink, sessions, whole};
use crate::{game_frame::obj, stock::Stock};
use godot::classes::{Node, Script, Time};
use godot::prelude::*;
static CHAT: Stock = Stock::new(
    "gs_chat_manager.gd",
    &[
        "handle_message",
        "_can_reach",
        "_same_team",
        "_broadcast_chat",
        "send_system_to",
        "broadcast_system",
        "chat_state",
        "_command_prefix",
    ],
);
static SESSION: Stock = Stock::new(
    "gs_client_session.gd",
    &[
        "is_playing",
        "is_active",
        "is_silenced",
        "is_admin",
        "has_permission",
    ],
);
static CLIENT: Stock = Stock::new("gs_client_chat.gd", &["send"]);
thread_local! {
 static RESULT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_result.gd").ok();
 static ERROR:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_error.gd").ok();
}
fn make(script: &Option<Gd<Script>>) -> Option<Obj> {
    script.as_ref()?.clone().call("new", &[]).try_to().ok()
}
fn fail(code: &str, message: &str) -> Variant {
    let Some(mut result) = RESULT.with(make) else {
        return Variant::nil();
    };
    let Some(mut error) = ERROR.with(make) else {
        return Variant::nil();
    };
    error.set("code", &code.to_variant());
    error.set("message", &message.to_variant());
    result.set("error", &error.to_variant());
    result.to_variant()
}
fn refused(code: i64) -> bool {
    matches!(code,0..=31|127..=159|0x00ad|0x061c|0x180e|0x200b..=0x200f|0x202a..=0x202e|0x2060..=0x2064|0x2066..=0x206f|0xfeff)
}
pub(super) fn clean(raw: &GString, limit: i64) -> GString {
    let mut text = String::new();
    let mut space = true;
    let mut count = 0;
    for ch in raw.to_string().chars() {
        let ch = if matches!(ch, '\t' | '\n' | '\r') {
            ' '
        } else {
            ch
        };
        if refused(ch as i64) || (space && ch == ' ') {
            continue;
        }
        if limit > 0 && count == limit {
            return GString::from(&text);
        }
        space = ch == ' ';
        text.push(ch);
        count += 1;
    }
    if space {
        text.pop();
    }
    GString::from(&text)
}
pub(crate) fn silenced(session: &mut Obj) -> bool {
    if SESSION.own(session) & 4 != 0 {
        return session.call("is_silenced", &[]).booleanize();
    }
    if !session.get("muted").booleanize() && !session.get("gagged").booleanize() {
        return false;
    }
    let expiry = whole(session, "mute_expires_at");
    if expiry > 0 && Time::singleton().get_unix_time_from_system() as i64 >= expiry {
        session.set("muted", &false.to_variant());
        session.set("gagged", &false.to_variant());
        session.set("mute_expires_at", &0i64.to_variant());
        return false;
    }
    true
}
fn reachable(chat: &mut Obj, session: &Obj) -> bool {
    if CHAT.own(chat) & 2 != 0 {
        return chat.call("_can_reach", vslice![*session]).booleanize();
    }
    let active = if SESSION.own(session) & 2 != 0 {
        session.clone().call("is_active", &[]).booleanize()
    } else {
        !matches!(whole(session, "state"), 5 | 6)
    };
    let id = whole(session, "peer_id");
    active
        && id > 0
        && chat
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|node| node.get_multiplayer())
            .is_some_and(|api| {
                api.has_multiplayer_peer() && api.get_peers().as_slice().contains(&(id as i32))
            })
}
fn team(a: &Obj, b: &Obj) -> bool {
    let key = |s: &Obj| {
        s.get("data")
            .to::<VarDictionary>()
            .get("team")
            .unwrap_or_default()
    };
    let one = key(a);
    let two = key(b);
    one.is_nil() || two.is_nil() || one == two
}
fn deliver(chat: &mut Obj, server: &mut Obj, session: &Obj, payload: &VarDictionary) -> bool {
    if !reachable(chat, session) {
        return false;
    }
    packets::send(
        server,
        whole(session, "peer_id"),
        &StringName::from("chat.line"),
        payload.clone(),
        2,
    );
    true
}
fn send_one(chat: &mut Obj, session: &Obj, text: &GString) {
    if CHAT.own(chat) & 16 != 0 {
        chat.call("send_system_to", vslice![*session, *text]);
        return;
    }
    let Some(mut server) = obj(chat, "server") else {
        return;
    };
    let line = vdict! {"kind"=>"system","name"=>&chat.get("system_prefix"),"text"=>text};
    deliver(chat, &mut server, session, &line);
}
fn all(chat: &mut Obj, text: &GString) {
    if CHAT.own(chat) & 32 != 0 {
        chat.call("broadcast_system", vslice![*text]);
        return;
    }
    let Some(mut server) = obj(chat, "server") else {
        return;
    };
    let line = vdict! {"kind"=>"system","name"=>&chat.get("system_prefix"),"text"=>text};
    for session in sessions::sessions(&mut server, true) {
        deliver(chat, &mut server, &session, &line);
    }
    crate::log_line::line("info", "chat", "system message", &vdict! {"text"=>text});
}
fn publish(chat: &mut Obj, session: &Obj, text: &GString, team_only: bool) {
    let Some(mut server) = obj(chat, "server") else {
        return;
    };
    let admin = if SESSION.own(session) & 8 != 0 {
        session.clone().call("is_admin", &[]).booleanize()
    } else {
        session.get("permissions").booleanize()
    };
    let payload = vdict! {"kind"=>if team_only{"team"}else{"all"},"userid"=>&session.get("userid"),"name"=>&session.get("display_name"),"text"=>text,"admin"=>admin};
    let custom = CHAT.own(chat) & 4 != 0;
    for other in sessions::sessions(&mut server, true) {
        if team_only
            && !(if custom {
                chat.call("_same_team", vslice![*session, other])
                    .booleanize()
            } else {
                team(session, &other)
            })
        {
            continue;
        }
        deliver(chat, &mut server, &other, &payload);
    }
}
fn submit(chat: &mut Obj, mut session: Obj, raw: GString, team_only: bool) -> Variant {
    let playing = if SESSION.own(&session) & 1 != 0 {
        session.call("is_playing", &[]).booleanize()
    } else {
        whole(&session, "state") == 4
    };
    if !playing {
        return fail("state", "You are not in the game yet.");
    }
    let Some(server) = obj(chat, "server") else {
        return Variant::nil();
    };
    let Some(config) = obj(&server, "config") else {
        return Variant::nil();
    };
    let limit = whole(&config, "chat_max_length");
    let mut text = clean(&raw, limit);
    if text.is_empty() {
        return fail("invalid", "Empty message.");
    }
    let userid = whole(&session, "userid");
    if let Some(mut limiter) = obj(chat, "_limiter")
        && !crate::gs_combat::resolve::allow_peer(&mut limiter, userid)
    {
        let who = session.call("label", &[]);
        crate::log_line::line("debug", "chat", "chat rate limited", &vdict! {"user"=>&who});
        send_one(
            chat,
            &session,
            &GString::from("You are sending messages too quickly."),
        );
        chat.emit_signal("message_blocked", vslice![session, "rate limited"]);
        return fail("rate_limited", "Sending too quickly.");
    }
    let line = text.to_string();
    let prefix = if CHAT.own(chat) & 128 != 0 {
        chat.call("_command_prefix", vslice![text])
            .stringify()
            .to_string()
    } else {
        config
            .get("chat_command_prefixes")
            .to::<PackedStringArray>()
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .find(|p| !p.is_empty() && line.starts_with(p))
            .unwrap_or_default()
    };
    if let Some(command) = line.strip_prefix(&prefix).filter(|_| !prefix.is_empty()) {
        return chat.call("_handle_command", vslice![session, command]);
    }
    if silenced(&mut session) {
        send_one(chat, &session, &GString::from("You are muted."));
        chat.emit_signal("message_blocked", vslice![session, "muted"]);
        return fail("forbidden", "You are muted.");
    }
    if let Some(mut bus) = obj(&server, "events")
        && let Some(event) = events::fire(
            &mut bus,
            "player_chat",
            vdict! {"userid"=>userid,"name"=>&session.get("display_name"),"text"=>&text,"team_only"=>team_only,"session"=>&session},
        )
    {
        if event.get("cancelled").booleanize() {
            let reason = event.get("cancel_reason").stringify();
            chat.emit_signal("message_blocked", vslice![session, reason]);
            return fail(
                "forbidden",
                &if reason.is_empty() {
                    "Message blocked.".to_owned()
                } else {
                    reason.to_string()
                },
            );
        }
        if let Some(value) = event
            .get("data")
            .to::<VarDictionary>()
            .get("text")
            .filter(|v| !v.is_nil())
        {
            text = clean(&value.stringify(), limit)
        }
        if text.is_empty() {
            return fail("invalid", "Empty message.");
        }
    }
    if CHAT.own(chat) & 8 != 0 {
        chat.call("_broadcast_chat", vslice![session, text, team_only]);
    } else {
        publish(chat, &session, &text, team_only)
    }
    let label = session.call("label", &[]);
    crate::log_line::line(
        "info",
        "chat",
        "chat",
        &vdict! {"user"=>&label,"team"=>team_only,"text"=>&text},
    );
    chat.emit_signal("message_sent", vslice![session, text, team_only]);
    let Some(mut result) = RESULT.with(make) else {
        return Variant::nil();
    };
    result.set("ok", &true.to_variant());
    result.set("_value", &text.to_variant());
    result.to_variant()
}
pub(super) fn handle(chat: &mut Obj, session: Obj, text: GString, team: bool) {
    if CHAT.own(chat) & 1 != 0 {
        chat.call("handle_message", vslice![session, text, team]);
    } else {
        submit(chat, session, text, team);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimServerChat {
    base: Base<Node>,
}
#[godot_api]
impl GSSimServerChat {
    #[func]
    fn sanitise(raw: GString, max_length: i64) -> GString {
        clean(&raw, max_length)
    }
    #[func]
    fn is_refused(code: i64) -> bool {
        refused(code)
    }
    #[func(gd_self)]
    fn handle_message(
        this: Gd<Self>,
        session: Option<Obj>,
        raw: GString,
        #[opt(default = false)] team_only: bool,
    ) -> Variant {
        let Some(session) = session else {
            return fail("state", "You are not in the game yet.");
        };
        submit(&mut this.upcast(), session, raw, team_only)
    }
    #[func(gd_self)]
    fn _can_reach(this: Gd<Self>, session: Option<Obj>) -> bool {
        let _entered = crate::stock::entered(&this, "_can_reach");
        session.is_some_and(|session| reachable(&mut this.upcast(), &session))
    }
    #[func]
    fn _same_team(&self, a: Obj, b: Obj) -> bool {
        team(&a, &b)
    }
    #[func(gd_self)]
    fn _broadcast_chat(this: Gd<Self>, session: Obj, text: GString, team_only: bool) {
        publish(&mut this.upcast(), &session, &text, team_only)
    }
    #[func(gd_self)]
    fn send_system_to(this: Gd<Self>, session: Option<Obj>, text: GString) {
        let _entered = crate::stock::entered(&this, "send_system_to");
        if let Some(session) = session {
            send_one(&mut this.upcast(), &session, &text)
        }
    }
    #[func(gd_self)]
    fn broadcast_system(this: Gd<Self>, text: GString) {
        let _entered = crate::stock::entered(&this, "broadcast_system");
        all(&mut this.upcast(), &text)
    }
    #[func(gd_self)]
    fn announce_action(this: Gd<Self>, text: GString) {
        let mut chat = this.upcast::<Object>();
        if obj(&chat, "server")
            .and_then(|s| obj(&s, "config"))
            .is_some_and(|cfg| cfg.get("announce_admin_actions").booleanize())
        {
            all(&mut chat, &text)
        }
    }
    #[func(gd_self)]
    fn announce_join(this: Gd<Self>, session: Obj) {
        let mut chat = this.upcast::<Object>();
        if chat.get("announce_joins").booleanize() {
            all(
                &mut chat,
                &GString::from(&format!(
                    "{} joined the game.",
                    session.get("display_name").stringify()
                )),
            )
        }
    }
    #[func(gd_self)]
    fn announce_leave(this: Gd<Self>, session: Obj) {
        let mut chat = this.upcast::<Object>();
        if chat.get("announce_joins").booleanize() {
            all(
                &mut chat,
                &GString::from(&format!(
                    "{} left the game.",
                    session.get("display_name").stringify()
                )),
            )
        }
    }
    #[func(gd_self)]
    fn greet(this: Gd<Self>, session: Obj) {
        let mut chat = this.upcast::<Object>();
        let Some(mut server) = obj(&chat, "server") else {
            return;
        };
        let payload = chat.call("chat_state", &[]).to::<VarDictionary>();
        deliver(&mut chat, &mut server, &session, &payload);
    }
    #[func(gd_self)]
    fn announce_state(this: Gd<Self>) {
        let mut chat = this.upcast::<Object>();
        let Some(mut server) = obj(&chat, "server") else {
            return;
        };
        let payload = chat.call("chat_state", &[]).to::<VarDictionary>();
        for session in sessions::sessions(&mut server, true) {
            deliver(&mut chat, &mut server, &session, &payload);
        }
        crate::log_line::line("info", "chat", "chat state", &payload);
    }
    #[func(gd_self)]
    fn broadcast_admin(this: Gd<Self>, from: GString, text: GString) {
        let mut chat = this.upcast::<Object>();
        let Some(mut server) = obj(&chat, "server") else {
            return;
        };
        let name = GString::from(&format!("{} {from}", chat.get("admin_prefix").stringify()));
        let payload = vdict! {"kind"=>"admin","name"=>&name,"text"=>&text};
        let mut recipients = 0i64;
        for mut session in sessions::sessions(&mut server, true) {
            let allowed = if SESSION.own(&session) & 16 != 0 {
                session.call("has_permission", vslice!["chat"]).booleanize()
            } else {
                session
                    .get("permissions")
                    .to::<PackedStringArray>()
                    .as_slice()
                    .iter()
                    .any(|s| matches!(s.to_string().as_str(), "root" | "chat"))
            };
            if allowed && deliver(&mut chat, &mut server, &session, &payload) {
                recipients += 1
            }
        }
        crate::log_line::line(
            "info",
            "chat",
            "admin chat",
            &vdict! {"from"=>&from,"text"=>&text,"recipients"=>recipients},
        );
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimServerClientChat {
    base: Base<Node>,
}
fn submit_line(link: &mut Obj, text: GString, team: bool) -> bool {
    packets::reply(
        link,
        &StringName::from("chat.submit"),
        vdict! {"text"=>&text,"team"=>team},
        2,
    )
}
#[godot_api]
impl GSSimServerClientChat {
    #[func(gd_self)]
    fn send(this: Gd<Self>, text: GString, #[opt(default = false)] team_only: bool) -> bool {
        obj(&this.upcast(), "link").is_some_and(|mut link| submit_line(&mut link, text, team_only))
    }
}
#[godot_api(secondary)]
impl GSSimServerClientLink {
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, text: GString, #[opt(default = false)] team_only: bool) {
        let mut link = this.upcast::<Object>();
        if !link.get("_connected").booleanize() {
            return;
        }
        let Some(mut chat) = obj(&link, "_chat") else {
            return;
        };
        if CLIENT.own(&chat) & 1 != 0 {
            chat.call("send", vslice![text, team_only]);
        } else {
            submit_line(&mut link, text, team_only);
        }
    }
}
