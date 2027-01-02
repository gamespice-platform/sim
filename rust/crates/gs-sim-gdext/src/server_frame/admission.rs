//! Address checks run before a peer acquires a session. Account checks run once the identity is known.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    Obj, events,
    nodes::GSSimServerFrameNode,
    packets,
    session_api::{self, GSSimServerSession},
    transport::{self, host},
    whole,
};
use crate::{
    game_frame::obj,
    gs_net::{
        moderation::{self, fail, success},
        service,
    },
    stock::Stock,
};
use godot::classes::{RefCounted, Script};
use godot::prelude::*;
thread_local! {
 static SESSION:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/server/gs_client_session.gd").ok();
 static LOG:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_log.gd").ok();
}
static SERVER: Stock = Stock::new(
    "gs_server_sessions.gd",
    &[
        "_address_of",
        "check_address_admission",
        "_ban_source",
        "addresses_in_use",
        "_wake_from_hibernation",
        "_maybe_hibernate",
    ],
);
static SESSION_API: Stock = Stock::new(
    "gs_client_session.gd",
    &["transition_to", "uid", "is_account", "_can_transition"],
);
static BAN: Stock = Stock::new(
    "gs_ban_manager.gd",
    &[
        "_check",
        "_player_message",
        "check_address",
        "check_uid",
        "check_session",
    ],
);
static GUARD: Stock = Stock::new("gs_address_guard.gd", &["check", "is_exempt", "count_for"]);
static MODERATION: Stock = Stock::new("gs_moderation_manager.gd", &["check_admission"]);
static ENVELOPE: Stock = Stock::new("gs_envelope.gd", &["forget"]);
pub(super) fn log(level: &str, channel: &str, text: &str, data: VarDictionary) {
    if let Some(mut logger) = LOG.with(|l| l.clone()) {
        logger.call(level, vslice![channel, text, data]);
    }
}
fn can_move(from: i64, to: i64) -> bool {
    if from == 6 {
        return false;
    }
    if to == 5 || to == 6 {
        return true;
    }
    match from {
        0 => to == 1,
        1 => matches!(to, 7 | 2 | 3),
        7 | 4 => matches!(to, 2 | 3),
        2 => to == 3,
        3 => matches!(to, 4 | 2),
        _ => false,
    }
}
pub(super) fn transition(session: &mut Obj, to: i64) -> bool {
    if SESSION_API.own(session) & 1 != 0 {
        return session.call("transition_to", vslice![to]).booleanize();
    }
    let from = whole(session, "state");
    if from == to {
        return true;
    }
    let valid = if SESSION_API.own(session) & 8 != 0 {
        session
            .call("_can_transition", vslice![from, to])
            .booleanize()
    } else {
        can_move(from, to)
    };
    if !valid {
        let states = [
            "CONNECTING",
            "AUTHENTICATING",
            "DOWNLOADING",
            "LOADING",
            "SPAWNED",
            "REJECTED",
            "DISCONNECTED",
            "PROFILE",
        ];
        let label = session.call("label", &[]);
        log(
            "warn",
            "session",
            "invalid state transition",
            vdict! {"user"=>&label,"from"=>states.get(from as usize).copied().unwrap_or("?"),"to"=>states.get(to as usize).copied().unwrap_or("?")},
        );
        return false;
    }
    session.set("state", &to.to_variant());
    session.set(
        "_state_entered_ms",
        &(godot::classes::Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    if to != 7 {
        session.set("profile_holds", &PackedStringArray::new().to_variant());
    }
    if to == 4 && whole(session, "spawned_at") == 0 {
        session.set("spawned_at", &session_api::unix().to_variant());
    }
    true
}
#[godot_api(secondary)]
impl GSSimServerSession {
    #[func(gd_self)]
    fn transition_to(this: Gd<Self>, new_state: i64) -> bool {
        let _entered = crate::stock::entered(&this, "transition_to");
        transition(&mut this.upcast(), new_state)
    }
    #[func]
    fn _can_transition(from: i64, to: i64) -> bool {
        can_move(from, to)
    }
    #[func(gd_self)]
    fn restart_state_clock(this: Gd<Self>) {
        this.upcast::<Object>().set(
            "_state_entered_ms",
            &(godot::classes::Time::singleton().get_ticks_msec() as i64).to_variant(),
        );
    }
    #[func(gd_self)]
    fn request_content(this: Gd<Self>, key: GString) {
        let mut session = this.upcast::<Object>();
        let requested = session.get("content_requested").stringify();
        let mut old = session.get("content_superseded").to::<PackedStringArray>();
        if !requested.is_empty() && requested != key && !old.as_slice().contains(&requested) {
            old.push(&requested);
        }
        if let Some(index) = old.as_slice().iter().position(|v| v == &key) {
            old.remove(index);
        }
        session.set("content_superseded", &old.to_variant());
        session.set("content_requested", &key.to_variant());
        session.set("content_key", &GString::new().to_variant());
        session.set("content_progress", &0.0f64.to_variant());
        session.set(
            "_state_entered_ms",
            &(godot::classes::Time::singleton().get_ticks_msec() as i64).to_variant(),
        );
    }
}
fn exempt(address: &GString) -> bool {
    matches!(
        address.to_string().as_str(),
        "127.0.0.1" | "::1" | "localhost"
    )
}
fn is_exempt(guard: &Obj, address: &GString) -> bool {
    let address = host(address);
    address.is_empty()
        || address == "unknown"
        || exempt(&address)
        || guard
            .get("exempt_addresses")
            .to::<PackedStringArray>()
            .as_slice()
            .iter()
            .any(|s| host(s) == address)
}
fn count(address: &GString, items: &PackedStringArray) -> i64 {
    let address = host(address);
    if address.is_empty() {
        return 0;
    }
    items
        .as_slice()
        .iter()
        .filter(|s| host(s) == address)
        .count() as i64
}
fn guard(guard: &mut Obj, address: &GString, items: &PackedStringArray) -> Option<Obj> {
    let limit = whole(guard, "limit");
    if limit <= 0 {
        return success(0i64.to_variant());
    }
    let hooks = GUARD.own(guard);
    if if hooks & 2 != 0 {
        guard.call("is_exempt", vslice![*address]).booleanize()
    } else {
        is_exempt(guard, address)
    } {
        return success(0i64.to_variant());
    }
    let current: i64 = if hooks & 4 != 0 {
        guard.call("count_for", vslice![*address, *items]).to()
    } else {
        count(address, items)
    };
    if current < limit {
        return success(current.to_variant());
    }
    let refused = (whole(guard, "refused") + 1).to_variant();
    guard.set("refused", &refused);
    fail(
        "forbidden",
        &format!("Too many connections from your address ({limit} allowed)."),
        &format!("{} already has {current}", host(address)),
    )
}
#[derive(GodotClass)]
#[class(init,tool,base=RefCounted)]
pub struct GSSimAddressGuard {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimAddressGuard {
    #[func(gd_self)]
    fn is_exempt(this: Gd<Self>, address: GString) -> bool {
        is_exempt(&this.upcast(), &address)
    }
    #[func(gd_self)]
    fn count_for(_this: Gd<Self>, address: GString, in_use: PackedStringArray) -> i64 {
        count(&address, &in_use)
    }
    #[func(gd_self)]
    fn check(this: Gd<Self>, address: GString, in_use: PackedStringArray) -> Option<Obj> {
        guard(&mut this.upcast(), &address, &in_use)
    }
}
fn duration(seconds: i64) -> String {
    match seconds {
        ..=0 => "permanent".to_owned(),
        1..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}
fn message(row: &VarDictionary) -> String {
    let reason = row
        .get("reason")
        .map_or_else(String::new, |v| v.stringify().to_string());
    let expiry = row
        .get("expires_at")
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    let prefix = if expiry <= 0 {
        "You are banned from this server".to_string()
    } else {
        format!(
            "You are banned for {}",
            duration(expiry - session_api::unix())
        )
    };
    if reason.is_empty() {
        format!("{prefix}.")
    } else {
        format!("{prefix}: {reason}")
    }
}
fn check(bans: &mut Obj, key: &str) -> Option<Obj> {
    if BAN.own(bans) & 1 != 0 {
        return bans.call("_check", vslice![key]).try_to().ok();
    }
    let mut rows = bans.get("_bans").to::<VarDictionary>();
    let Some(row) = rows.get(key).and_then(|v| v.try_to::<VarDictionary>().ok()) else {
        return success(Variant::nil());
    };
    let expiry = row
        .get("expires_at")
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    if expiry > 0 && session_api::unix() >= expiry {
        rows.remove(key);
        bans.set("_dirty", &true.to_variant());
        return success(Variant::nil());
    }
    let reason = row
        .get("reason")
        .map_or_else(String::new, |v| v.stringify().to_string());
    let text = if BAN.own(bans) & 2 != 0 {
        bans.call("_player_message", vslice![row])
            .stringify()
            .to_string()
    } else {
        message(&row)
    };
    let result = fail("forbidden", &text, &format!("ban {key}, reason: {reason}"))?;
    obj(&result, "error")?.set("context", &row.to_variant());
    Some(result)
}
fn check_address(bans: &mut Obj, address: &GString) -> Option<Obj> {
    if BAN.own(bans) & 4 != 0 {
        return bans.call("check_address", vslice![*address]).try_to().ok();
    }
    if address.is_empty() {
        return success(Variant::nil());
    }
    check(bans, &format!("ip:{}", host(address)))
}
fn uid(session: &Obj) -> GString {
    if SESSION_API.own(session) & 2 != 0 {
        return session.clone().call("uid", &[]).stringify();
    }
    session_api::name(session, "uid")
}
fn check_uid(bans: &mut Obj, uid: &GString) -> Option<Obj> {
    if BAN.own(bans) & 8 != 0 {
        return bans.call("check_uid", vslice![*uid]).try_to().ok();
    }
    if uid.is_empty() {
        return success(Variant::nil());
    }
    check(bans, &format!("uid:{uid}"))
}
fn denied(result: &Obj) -> bool {
    !result.get("ok").booleanize()
}
fn check_session(bans: &mut Obj, session: &Obj) -> Option<Obj> {
    if BAN.own(bans) & 16 != 0 {
        return bans.call("check_session", vslice![*session]).try_to().ok();
    }
    let address = session.get("address").stringify();
    let result = check_address(bans, &address)?;
    if denied(&result) {
        return Some(result);
    }
    let result = check_uid(bans, &uid(session))?;
    if denied(&result) {
        return Some(result);
    }
    let account = if SESSION_API.own(session) & 4 != 0 {
        session.clone().call("is_account", &[]).booleanize()
    } else {
        obj(session, "identity").is_some_and(|id| !id.get("is_guest").booleanize())
    };
    if !account && !address.is_empty() {
        return check(bans, &format!("gip:{}", host(&address)));
    }
    success(Variant::nil())
}
fn admission(server: &mut Obj, address: &GString, session: Option<&Obj>) -> Option<Obj> {
    if let Some(mut bans) = obj(server, "bans") {
        let result = match session {
            Some(s) => check_session(&mut bans, s),
            None => check_address(&mut bans, address),
        }?;
        if denied(&result) {
            return Some(result);
        }
    }
    let source = if SERVER.own(server) & 4 != 0 {
        server.call("_ban_source", &[]).try_to::<Obj>().ok()
    } else {
        service("gs_ban_source")
    };
    if let Some(mut source) = source {
        let uid = session.map(uid).unwrap_or_default();
        let result = if MODERATION.extends(&source) && MODERATION.own(&source) == 0 {
            moderation::admission(&mut source, &uid, address)
        } else if source.has_method("check_admission") {
            source
                .call("check_admission", vslice![uid, *address])
                .try_to::<Obj>()
                .ok()
                .filter(|v| v.has_method("value_or"))
        } else {
            if !server.get("_warned_about_ban_source").booleanize() {
                server.set("_warned_about_ban_source", &true.to_variant());
                log(
                    "error",
                    "server",
                    "a gs_ban_source is registered but cannot answer check_admission(uid, address); its bans are enforced by nothing",
                    vdict! {"service"=>&source.to_variant().stringify()},
                );
            }
            None
        };
        if let Some(result) = result.filter(denied) {
            return Some(result);
        }
    }
    if session.is_none()
        && let Some(mut limit) = obj(server, "address_guard")
    {
        let used: PackedStringArray = if SERVER.own(server) & 8 != 0 {
            server.call("addresses_in_use", &[]).to()
        } else {
            session_api::addresses(server)
        };
        let result = if GUARD.own(&limit) & 1 != 0 {
            limit.call("check", vslice![*address, used]).try_to().ok()
        } else {
            guard(&mut limit, address, &used)
        }?;
        if denied(&result) {
            return Some(result);
        }
    }
    success(Variant::nil())
}

fn register(server: &mut Obj, session: &Obj) {
    let peer = whole(session, "peer_id");
    let user = whole(session, "userid");
    server
        .get("_sessions")
        .to::<VarDictionary>()
        .set(peer, session);
    server
        .get("_by_userid")
        .to::<VarDictionary>()
        .set(user, peer);
}
pub(super) fn remove(server: &mut Obj, peer: i64) -> Option<Obj> {
    let session = server
        .get("_sessions")
        .to::<VarDictionary>()
        .remove(peer)?
        .try_to::<Obj>()
        .ok()?;
    server
        .get("_by_userid")
        .to::<VarDictionary>()
        .remove(whole(&session, "userid"));
    Some(session)
}
fn next(server: &mut Obj) -> i64 {
    let id = whole(server, "_next_userid");
    server.set("_next_userid", &(id + 1).to_variant());
    id
}
fn connect(server: &mut Obj, peer: i64) {
    let hooks = SERVER.own(server);
    let address = if hooks & 1 != 0 {
        server.call("_address_of", vslice![peer]).stringify()
    } else {
        transport::address(server, peer)
    };
    let from = host(&address);
    if !exempt(&from)
        && let Some(mut limiter) = obj(server, "_connect_limiter")
        && !crate::gs_combat::resolve::allow_address(&mut limiter, &from)
    {
        log(
            "warn",
            "server",
            "connection refused: too many attempts",
            vdict! {"from"=>&address},
        );
        super::signon::close(server, peer);
        return;
    }
    let admitted = if hooks & 2 != 0 {
        server
            .call("check_address_admission", vslice![address])
            .try_to::<Obj>()
            .ok()
    } else {
        admission(server, &address, None)
    };
    let Some(result) = admitted else {
        return;
    };
    if denied(&result) {
        if let Some(error) = obj(&result, "error") {
            log(
                "info",
                "server",
                "connection refused",
                vdict! {"from"=>&address,"why"=>&error.get("detail")},
            );
            super::signon::reject_peer(server, peer, &error.get("message").stringify());
        }
        return;
    }
    let Some(mut script) = SESSION.with(|s| s.clone()) else {
        return;
    };
    let id = next(server);
    let Ok(mut session) = script.call("new", vslice![id, peer]).try_to::<Obj>() else {
        return;
    };
    session.set("address", &address.to_variant());
    register(server, &session);
    transition(&mut session, 1);
    log(
        "info",
        "server",
        "client connecting",
        vdict! {"userid"=>id,"from"=>&address},
    );
    server.call("_wake_from_hibernation", &[]);
    server.emit_signal("client_state_changed", vslice![session]);
    if let Some(mut bus) = obj(server, "events") {
        events::fire(
            &mut bus,
            "client_connect",
            vdict! {"userid"=>id,"address"=>&address},
        );
    }
    super::signon::challenge(server, &session);
}
fn disconnect(server: &mut Obj, peer: i64) {
    if let Some(mut envelope) = obj(server, "envelope") {
        if ENVELOPE.own(&envelope) != 0 {
            envelope.call("forget", vslice![peer]);
        } else {
            packets::forget(&envelope, peer);
        }
    }
    let Some(mut session) = server
        .get("_sessions")
        .to::<VarDictionary>()
        .get(peer)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    server.call("_remember_silence", vslice![session]);
    transition(&mut session, 6);
    remove(server, peer);
    let id = whole(&session, "userid");
    let name = session.get("display_name");
    let played = session_api::unix() - whole(&session, "connected_at");
    log(
        "info",
        "server",
        "client disconnected",
        vdict! {"userid"=>id,"name"=>&name,"played"=>played},
    );
    server.emit_signal("client_disconnected", vslice![session, ""]);
    if let Some(mut bus) = obj(server, "events") {
        events::fire(
            &mut bus,
            "client_disconnect",
            vdict! {"userid"=>id,"name"=>&name},
        );
    }
    server.call("_maybe_hibernate", &[]);
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func]
    fn uid_key(uid: GString) -> GString {
        GString::from(&format!("uid:{uid}"))
    }
    #[func]
    fn ip_key(address: GString) -> GString {
        GString::from(&format!("ip:{}", host(&address)))
    }
    #[func]
    fn guest_ip_key(address: GString) -> GString {
        GString::from(&format!("gip:{}", host(&address)))
    }
    #[func]
    fn normalise_address(address: GString) -> GString {
        host(&address)
    }
    #[func]
    fn format_duration(seconds: i64) -> GString {
        GString::from(&duration(seconds))
    }
    #[func(gd_self)]
    fn _check(this: Gd<Self>, key: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_check");
        check(&mut this.upcast(), &key.to_string())
    }
    #[func(gd_self)]
    fn check_uid(this: Gd<Self>, uid: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "check_uid");
        check_uid(&mut this.upcast(), &uid)
    }
    #[func(gd_self)]
    fn check_address(this: Gd<Self>, address: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "check_address");
        check_address(&mut this.upcast(), &address)
    }
    #[func(gd_self)]
    fn check_session(this: Gd<Self>, session: Obj) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "check_session");
        check_session(&mut this.upcast(), &session)
    }
    #[func(gd_self)]
    fn guests_refused_at(this: Gd<Self>, address: GString) -> bool {
        check(&mut this.upcast(), &format!("gip:{}", host(&address))).is_some_and(|v| denied(&v))
    }
    #[func(gd_self)]
    fn _player_message(_this: Gd<Self>, ban: VarDictionary) -> GString {
        GString::from(&message(&ban))
    }
    #[func(gd_self)]
    fn check_address_admission(this: Gd<Self>, address: GString) -> Option<Obj> {
        admission(&mut this.upcast(), &address, None)
    }
    #[func(gd_self)]
    fn check_identity_admission(this: Gd<Self>, session: Option<Obj>) -> Option<Obj> {
        let Some(session) = session else {
            return fail("invalid", "No session.", "");
        };
        admission(
            &mut this.upcast(),
            &session.get("address").stringify(),
            Some(&session),
        )
    }
    #[func(gd_self)]
    fn _on_peer_connected(this: Gd<Self>, peer_id: i64) {
        connect(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _on_peer_disconnected(this: Gd<Self>, peer_id: i64) {
        disconnect(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn adopt_session(this: Gd<Self>, session: Option<Obj>) -> Option<Obj> {
        let mut server = this.upcast::<Object>();
        let Some(mut session) = session else {
            return fail("invalid", "No session.", "");
        };
        let peer = whole(&session, "peer_id");
        if server
            .get("_sessions")
            .to::<VarDictionary>()
            .contains_key(peer)
        {
            return fail(
                "state",
                "That peer id already has a session.",
                &format!("peer {peer}"),
            );
        }
        if whole(&session, "userid") <= 0 {
            session.set("userid", &next(&mut server).to_variant());
        }
        session.set("local", &true.to_variant());
        register(&mut server, &session);
        server.emit_signal("client_state_changed", vslice![session]);
        success(session.to_variant())
    }
    #[func(gd_self)]
    fn release_session(this: Gd<Self>, peer_id: i64) -> Option<Obj> {
        match remove(&mut this.upcast(), peer_id) {
            Some(session) => success(session.to_variant()),
            None => fail("invalid", "No session on that peer id.", ""),
        }
    }
}
