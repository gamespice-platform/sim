// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    Obj,
    nodes::GSSimServerFrameNode,
    packets::{GSSimServerClientLink, GSSimServerEnvelope},
    sessions, whole,
};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{RefCounted, Time};
use godot::prelude::*;
static SESSION: Stock = Stock::new(
    "gs_client_session.gd",
    &["is_active", "is_authenticated", "uid"],
);
static ENVELOPE: Stock = Stock::new("gs_envelope.gd", &["kinds", "required_kinds"]);
fn ms() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
pub(super) fn unix() -> i64 {
    Time::singleton().get_unix_time_from_system() as i64
}
pub(super) fn name(session: &Obj, key: &str) -> GString {
    obj(session, "identity")
        .map(|value| value.get(key))
        .filter(|v| !v.is_nil())
        .map_or_else(GString::new, |v| v.stringify())
}
fn authenticated(session: &Obj) -> bool {
    let Some(mut identity) = obj(session, "identity") else {
        return false;
    };
    !identity.has_method("is_valid") || identity.call("is_valid", &[]).booleanize()
}
pub(super) fn active(session: &Obj) -> bool {
    if SESSION.own(session) & 1 != 0 {
        return session.clone().call("is_active", &[]).booleanize();
    }
    !matches!(whole(session, "state"), 5 | 6)
}
fn set_silence(session: &mut Obj, voice: bool, text: bool, seconds: i64) {
    session.set("muted", &voice.to_variant());
    session.set("gagged", &text.to_variant());
    session.set(
        "mute_expires_at",
        &(if seconds > 0 { unix() + seconds } else { 0 }).to_variant(),
    );
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimServerSession {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimServerSession {
    #[func(gd_self)]
    fn state_name(this: Gd<Self>) -> GString {
        GString::from(match whole(&this.upcast(), "state") {
            0 => "CONNECTING",
            1 => "AUTHENTICATING",
            2 => "DOWNLOADING",
            3 => "LOADING",
            4 => "SPAWNED",
            5 => "REJECTED",
            6 => "DISCONNECTED",
            7 => "PROFILE",
            _ => "?",
        })
    }
    #[func(gd_self)]
    fn time_in_state(this: Gd<Self>) -> f64 {
        (ms() - whole(&this.upcast(), "_state_entered_ms")) as f64 / 1000.
    }
    #[func(gd_self)]
    fn is_active(this: Gd<Self>) -> bool {
        !matches!(whole(&this.upcast(), "state"), 5 | 6)
    }
    #[func(gd_self)]
    fn is_playing(this: Gd<Self>) -> bool {
        whole(&this.upcast(), "state") == 4
    }
    #[func(gd_self)]
    fn is_authenticated(this: Gd<Self>) -> bool {
        authenticated(&this.upcast())
    }
    #[func(gd_self)]
    fn is_account(this: Gd<Self>) -> bool {
        let mut session = this.upcast::<Object>();
        let ok = if SESSION.own(&session) & 2 != 0 {
            session.call("is_authenticated", &[]).booleanize()
        } else {
            authenticated(&session)
        };
        ok && obj(&session, "identity")
            .is_some_and(|identity| !identity.get("is_guest").booleanize())
    }
    #[func(gd_self)]
    fn uid(this: Gd<Self>) -> GString {
        name(&this.upcast(), "uid")
    }
    #[func(gd_self)]
    fn username(this: Gd<Self>) -> GString {
        name(&this.upcast(), "username")
    }
    #[func(gd_self)]
    fn touch(this: Gd<Self>) {
        this.upcast::<Object>()
            .set("last_seen_ms", &ms().to_variant())
    }
    #[func(gd_self)]
    fn idle_seconds(this: Gd<Self>) -> f64 {
        (ms() - whole(&this.upcast(), "last_seen_ms")) as f64 / 1000.
    }
    #[func(gd_self)]
    fn connected_seconds(this: Gd<Self>) -> i64 {
        unix() - whole(&this.upcast(), "connected_at")
    }
    #[func(gd_self)]
    fn is_silenced(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "is_silenced");
        super::chat::silenced(&mut this.upcast())
    }
    #[func(gd_self)]
    fn silence(this: Gd<Self>, voice: bool, text: bool, #[opt(default = 0)] duration_sec: i64) {
        set_silence(&mut this.upcast(), voice, text, duration_sec)
    }
    #[func(gd_self)]
    fn unsilence(this: Gd<Self>) {
        set_silence(&mut this.upcast(), false, false, 0)
    }
    #[func(gd_self)]
    fn is_admin(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("permissions").booleanize()
    }
    #[func(gd_self)]
    fn has_permission(this: Gd<Self>, flag: GString) -> bool {
        flag.is_empty()
            || this
                .upcast::<Object>()
                .get("permissions")
                .to::<PackedStringArray>()
                .as_slice()
                .iter()
                .any(|held| held == &flag || *held == "root")
    }
    #[func(gd_self)]
    fn label(this: Gd<Self>) -> GString {
        let mut session = this.upcast::<Object>();
        let user = if SESSION.own(&session) & 4 != 0 {
            session.call("uid", &[]).stringify()
        } else {
            name(&session, "uid")
        };
        let text = format!(
            "#{} {}",
            whole(&session, "userid"),
            session.get("display_name").stringify()
        );
        GString::from(&if user.is_empty() {
            text
        } else {
            format!("{text} <{user}>")
        })
    }
}
fn rows(server: &Obj, items: Vec<Obj>) -> godot::builtin::AnyArray {
    let out = server.get("_empty_sessions").call("duplicate", &[]);
    for item in items {
        out.call("append", vslice![item]);
    }
    out.to()
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _silence_sec(this: Gd<Self>, session: Option<Obj>) -> f64 {
        sessions::stock_silence(&this.upcast(), session.as_ref())
    }
    #[func(gd_self)]
    fn session_of(this: Gd<Self>, peer_id: i64) -> Option<Obj> {
        this.upcast::<Object>()
            .get("_sessions")
            .to::<VarDictionary>()
            .get(peer_id)?
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn session_by_userid(this: Gd<Self>, userid: i64) -> Option<Obj> {
        let server = this.upcast::<Object>();
        let peer = server.get("_by_userid").to::<VarDictionary>().get(userid)?;
        server
            .get("_sessions")
            .to::<VarDictionary>()
            .get(&peer)?
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn sessions(this: Gd<Self>) -> godot::builtin::AnyArray {
        let server = this.upcast::<Object>();
        let items = server
            .get("_sessions")
            .to::<VarDictionary>()
            .values_array()
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .collect();
        rows(&server, items)
    }
    #[func(gd_self)]
    fn playing_sessions(this: Gd<Self>) -> godot::builtin::AnyArray {
        let _entered = crate::stock::entered(&this, "playing_sessions");
        let mut server = this.upcast::<Object>();
        let items = sessions::sessions(&mut server, true);
        rows(&server, items)
    }
    #[func(gd_self)]
    fn player_count(this: Gd<Self>) -> i64 {
        sessions::sessions(&mut this.upcast(), true).len() as i64
    }
    #[func(gd_self)]
    fn sessions_from(this: Gd<Self>, address: GString) -> godot::builtin::AnyArray {
        let mut server = this.upcast::<Object>();
        let host = super::transport::host(&address);
        let entries = if host.is_empty() {
            Vec::new()
        } else {
            sessions::sessions(&mut server, false)
                .into_iter()
                .filter(|session| {
                    active(session)
                        && super::transport::host(&session.get("address").stringify()) == host
                })
                .collect()
        };
        rows(&server, entries)
    }
    #[func(gd_self)]
    fn addresses_in_use(this: Gd<Self>) -> PackedStringArray {
        addresses(&mut this.upcast())
    }
    #[func(gd_self)]
    fn tickrate(this: Gd<Self>) -> i64 {
        obj(&this.upcast(), "config").map_or(0, |cfg| whole(&cfg, "tickrate"))
    }
    #[func(gd_self)]
    fn pending_tickrate(this: Gd<Self>) -> i64 {
        whole(&this.upcast(), "_pending_tickrate")
    }
}
pub(super) fn addresses(server: &mut Obj) -> PackedStringArray {
    let mut out = PackedStringArray::new();
    for session in sessions::sessions(server, false) {
        if active(&session) {
            out.push(&session.get("address").stringify())
        }
    }
    out
}

pub(super) fn advert(envelope: &mut Obj) -> VarDictionary {
    let hooks = ENVELOPE.own(envelope);
    let mut out = VarDictionary::new();
    for (mask, key, method) in [(1, "kinds", "kinds"), (2, "required", "required_kinds")] {
        let rows = if hooks & mask != 0 {
            envelope.call(method, &[]).to::<PackedStringArray>()
        } else {
            kinds(envelope, mask == 2)
        };
        let mut list = VarArray::new();
        for row in rows.as_slice() {
            list.push(&row.to_variant())
        }
        out.set(key, &list);
    }
    out
}
fn kinds(envelope: &Obj, required: bool) -> PackedStringArray {
    let map = envelope.get("_kinds").to::<VarDictionary>();
    let mut keys = map
        .iter_shared()
        .filter_map(|(key, row)| {
            let present = !required || row.to::<VarDictionary>().at("required").booleanize();
            present.then(|| key.stringify().to_string())
        })
        .collect::<Vec<_>>();
    keys.sort();
    let mut out = PackedStringArray::new();
    for key in keys {
        out.push(&GString::from(&key))
    }
    out
}
#[godot_api(secondary)]
impl GSSimServerEnvelope {
    #[func(gd_self)]
    fn knows(this: Gd<Self>, kind: StringName) -> bool {
        this.upcast::<Object>()
            .get("_kinds")
            .to::<VarDictionary>()
            .contains_key(&kind)
    }
    #[func(gd_self)]
    fn is_required(this: Gd<Self>, kind: StringName) -> bool {
        this.upcast::<Object>()
            .get("_kinds")
            .to::<VarDictionary>()
            .get(&kind)
            .is_some_and(|entry| entry.to::<VarDictionary>().at("required").booleanize())
    }
    #[func(gd_self)]
    fn kinds(this: Gd<Self>) -> PackedStringArray {
        kinds(&this.upcast(), false)
    }
    #[func(gd_self)]
    fn required_kinds(this: Gd<Self>) -> PackedStringArray {
        kinds(&this.upcast(), true)
    }
    #[func(gd_self)]
    fn advert(this: Gd<Self>) -> VarDictionary {
        advert(&mut this.upcast())
    }
}
#[godot_api(secondary)]
impl GSSimServerClientLink {
    #[func(gd_self)]
    fn is_connected_to_server(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_connected").booleanize()
    }
    #[func(gd_self)]
    fn is_playing(this: Gd<Self>) -> bool {
        whole(&this.upcast(), "phase") == 5
    }
    #[func(gd_self)]
    fn _set_phase(this: Gd<Self>, new_phase: i64, text: GString) {
        let mut client = this.upcast::<Object>();
        if whole(&client, "phase") == new_phase {
            return;
        }
        client.set("phase", &new_phase.to_variant());
        client.emit_signal("phase_changed", vslice![new_phase, text]);
    }
}
