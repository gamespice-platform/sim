//! The same challenge and nonce are used on every retry. Content and the
//! replicated cvars precede the load instruction on the reliable lane.
use super::{
    Obj,
    admission::{self, log},
    descriptor, events,
    nodes::GSSimServerFrameNode,
    packets, replicated, services, session_api, sessions, whole,
};
use crate::any_dict::Opt;
use crate::{
    game_frame::obj,
    gs_net::{
        moderation::{fail, success},
        service,
    },
    stock::Stock,
};
use godot::classes::{Node, Script, Time};
use godot::prelude::*;
thread_local! {
    static SIGNON:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/net/gs_signon.gd").ok();
    static SERVER:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/server/gs_server.gd").ok();
    static HASH:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_hash.gd").ok();
}
static FLOW: Stock = Stock::new(
    "gs_server_signon.gd",
    &[
        "_handshake_challenge",
        "_handshake_fields",
        "_ticket_nonce_for",
        "_auth_strategy_name",
        "_auth_join_audience",
        "_resend_challenge",
        "_send_load_game",
        "_send_replicated_cvars",
    ],
);
static TEARDOWN: Stock = Stock::new(
    "gs_server_teardown.gd",
    &[
        "kick",
        "_reject_session",
        "_reject_peer",
        "_notify_peer_disconnect",
        "_disconnect_peer",
    ],
);
static TICK: Stock = Stock::new("gs_server_tick.gd", &["_join_timeout"]);
static CVAR: Stock = Stock::new("gs_convar.gd", &["get_string"]);
static ENV: Stock = Stock::new("gs_envelope.gd", &["advert", "forget"]);
static GAME: Stock = Stock::new("gs_game_manager_state.gd", &["current_content_key"]);
fn nonce(session: &mut Obj) -> GString {
    let mut token = session.get("ticket_nonce").stringify();
    if token.is_empty()
        && let Some(mut hash) = HASH.with(|script| script.clone())
    {
        token = hash.call("random_token", vslice![16i64]).stringify();
        session.set("ticket_nonce", &token.to_variant());
    }
    token
}
fn auth(audience: bool) -> GString {
    let Some(mut server) = service("gs_auth_server") else {
        return if audience {
            GString::new()
        } else {
            GString::from("none")
        };
    };
    let method = if audience {
        "join_audience"
    } else {
        "strategy_name"
    };
    if !server.has_method(method) {
        return if audience {
            GString::new()
        } else {
            GString::from("unknown")
        };
    }
    let text = server.call(method, &[]).stringify();
    if audience { text } else { text.to_lower() }
}
fn cvar(server: &Obj, name: &str) -> GString {
    let Some(mut cvar) = obj(server, name) else {
        return GString::new();
    };
    if CVAR.own(&cvar) != 0 {
        return cvar.call("get_string", &[]).stringify();
    }
    cvar.get("_value").stringify()
}
fn fields(server: &mut Obj, session: &mut Obj) -> VarDictionary {
    let hooks = FLOW.own(server);
    let revision = SIGNON
        .with(|s| s.clone())
        .zip(SERVER.with(|s| s.clone()))
        .map_or_else(GString::new, |(mut script, s)| {
            script.call("revision", vslice![varray![&s]]).stringify()
        });
    let envelope = obj(server, "envelope").map_or_else(VarDictionary::new, |mut env| {
        if ENV.own(&env) & 1 != 0 {
            env.call("advert", &[]).to()
        } else {
            session_api::advert(&mut env)
        }
    });
    let config = obj(server, "config").map_or_else(Variant::nil, |cfg| cfg.get("server_id"));
    let method = if hooks & 8 != 0 {
        server.call("_auth_strategy_name", &[]).stringify()
    } else {
        auth(false)
    };
    let token = if hooks & 4 != 0 {
        server
            .call("_ticket_nonce_for", vslice![*session])
            .stringify()
    } else {
        nonce(session)
    };
    vdict! {"protocol"=>2i64,"signon"=>&revision,"kinds"=>&envelope,"hostname"=>&cvar(server,"_cv_hostname"),
    "server_id"=>&config,"needs_password"=>!cvar(server,"_cv_password").is_empty(),"userid"=>whole(session,"userid"),
    "auth"=>&method,"ticket_nonce"=>&token}
}
fn payload(server: &mut Obj, session: &mut Obj) -> VarDictionary {
    let hooks = FLOW.own(server);
    if hooks & 1 != 0 {
        return server.call("_handshake_challenge", vslice![*session]).to();
    }
    let mut out: VarDictionary = if hooks & 2 != 0 {
        server.call("_handshake_fields", vslice![*session]).to()
    } else {
        fields(server, session)
    };
    let audience = if hooks & 16 != 0 {
        server.call("_auth_join_audience", &[]).stringify()
    } else {
        auth(true)
    };
    if !audience.is_empty() {
        out.set("join_audience", &audience);
    }
    let addons = server.get("addon_set");
    if !addons.call("is_empty", &[]).booleanize() {
        out.set("addons", &addons.call("duplicate", vslice![true]));
        if let Some(config) = obj(server, "config") {
            let urls = config.get("content_base_urls").to::<PackedStringArray>();
            if !urls.is_empty() {
                let mut list = VarArray::new();
                for url in urls.as_slice() {
                    list.push(&url.to_variant());
                }
                out.set("content_base_urls", &list);
            }
        }
    }
    out
}
pub(super) fn challenge(server: &mut Obj, session: &Obj) {
    let data = payload(server, &mut session.clone());
    packets::send(
        server,
        whole(session, "peer_id"),
        &StringName::from("signon.challenge"),
        data,
        0,
    );
}
pub(super) fn resend(server: &mut Obj, session: &mut Obj) {
    if FLOW.own(server) & 32 != 0 {
        server.call("_resend_challenge", vslice![*session]);
        return;
    }
    let n = whole(session, "challenges_sent") + 1;
    session.set("challenges_sent", &n.to_variant());
    log(
        "info",
        "server",
        "challenge repeated: no credentials yet",
        vdict! {"userid"=>whole(session,"userid"),"attempt"=>n},
    );
    challenge(server, session);
}
fn can_send(server: &Obj, peer: i64) -> bool {
    let Ok(node) = server.clone().try_cast::<Node>() else {
        return false;
    };
    node.get_multiplayer()
        .and_then(|api| api.get_multiplayer_peer())
        .is_some()
        && !services::session(server, peer, false).is_some_and(|s| s.get("local").booleanize())
}
fn notify(server: &mut Obj, peer: i64, reason: &GString, why: Option<&Obj>) {
    if TEARDOWN.own(server) & 8 != 0 {
        server.call(
            "_notify_peer_disconnect",
            vslice![peer, *reason, why.cloned()],
        );
        return;
    }
    if !can_send(server, peer) {
        return;
    }
    let mut payload = vdict! {"reason"=>reason};
    if let Some(error) = why {
        payload.set("code", &error.get("code"));
        payload.set("detail", &error.get("detail"));
    }
    packets::send(
        server,
        peer,
        &StringName::from("signon.disconnect"),
        payload,
        0,
    );
}
pub(super) fn close(server: &mut Obj, peer: i64) {
    if TEARDOWN.own(server) & 16 != 0 {
        server.call("_disconnect_peer", vslice![peer]);
        return;
    }
    if can_send(server, peer) {
        server.call_deferred("_close_peer", vslice![peer]);
    }
}
fn forget(server: &mut Obj, peer: i64) {
    admission::remove(server, peer);
    if let Some(mut env) = obj(server, "envelope") {
        if ENV.own(&env) & 2 != 0 {
            env.call("forget", vslice![peer]);
        } else {
            packets::forget(&env, peer);
        }
    }
}
pub(super) fn reject_peer(server: &mut Obj, peer: i64, reason: &GString) {
    if TEARDOWN.own(server) & 4 != 0 {
        server.call("_reject_peer", vslice![peer, *reason]);
        return;
    }
    notify(server, peer, reason, None);
    close(server, peer);
}
fn reject(server: &mut Obj, session: &mut Obj, reason: &GString, why: Option<&Obj>) {
    if TEARDOWN.own(server) & 2 != 0 {
        server.call("_reject_session", vslice![*session, *reason, why.cloned()]);
        return;
    }
    let peer = whole(session, "peer_id");
    session.set("reject_reason", &reason.to_variant());
    admission::transition(session, 5);
    server.emit_signal("client_state_changed", vslice![*session]);
    notify(server, peer, reason, why);
    close(server, peer);
    forget(server, peer);
}
pub(super) fn kick(
    server: &mut Obj,
    session: &mut Obj,
    reason: &GString,
    why: Option<&Obj>,
) -> Option<Obj> {
    if TEARDOWN.own(server) & 1 != 0 {
        return server
            .call("kick", vslice![*session, *reason, why.cloned()])
            .try_to()
            .ok();
    }
    if !session_api::active(session) {
        return fail("invalid", "No such player.", "");
    }
    let peer = whole(session, "peer_id");
    let label = session.call("label", &[]);
    log(
        "info",
        "server",
        "kicked",
        vdict! {"user"=>&label,"reason"=>reason},
    );
    notify(server, peer, reason, why);
    server.call("_remember_silence", vslice![*session]);
    admission::transition(session, 6);
    close(server, peer);
    forget(server, peer);
    server.emit_signal("client_disconnected", vslice![*session, *reason]);
    if let Some(mut bus) = obj(server, "events") {
        events::fire(
            &mut bus,
            "client_kicked",
            vdict! {"userid"=>whole(session,"userid"),"name"=>&session.get("display_name"),"reason"=>reason},
        );
    }
    success(session.to_variant())
}
pub(super) fn timeout(server: &mut Obj, session: &mut Obj) {
    if TICK.own(server) != 0 {
        server.call("_join_timeout", vslice![*session]);
        return;
    }
    let state = session.call("state_name", &[]).stringify();
    let holds = session.get("profile_holds").to::<PackedStringArray>();
    let held = holds
        .as_slice()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let label = session.call("label", &[]);
    let seconds = session.call("time_in_state", &[]).to::<f64>() as i64;
    log(
        "info",
        "server",
        "timed out during join",
        vdict! {"user"=>&label,"state"=>&state,"seconds"=>seconds,"held_by"=>held},
    );
    let stage = if whole(session, "state") == 7 {
        GString::from("setting up a profile")
    } else {
        state.to_lower()
    };
    kick(
        server,
        session,
        &GString::from(&format!("Timed out while {stage}")),
        None,
    );
}
fn text(payload: &VarDictionary, key: &str) -> GString {
    payload
        .get(key)
        .filter(|v| v.try_to::<GString>().is_ok() || v.try_to::<StringName>().is_ok())
        .map_or_else(GString::new, |v| v.stringify())
}
fn load(server: &mut Obj, session: &mut Obj) {
    let hooks = FLOW.own(server);
    if hooks & 64 != 0 {
        server.call("_send_load_game", vslice![*session]);
        return;
    }
    let info = obj(server, "games").map_or_else(VarDictionary::new, |mut games| {
        games.call("load_info", &[]).to()
    });
    if hooks & 128 != 0 {
        server.call("_send_replicated_cvars", vslice![*session]);
    } else {
        replicated::send(server, Some(session.clone()));
    }
    session.set(
        "_state_entered_ms",
        &(Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    packets::send(
        server,
        whole(session, "peer_id"),
        &StringName::from("game.load"),
        info,
        0,
    );
}
fn ready(server: &mut Obj, peer: i64, payload: &VarDictionary) {
    let Some(mut session) = services::session(server, peer, true) else {
        return;
    };
    if whole(&session, "state") != 2 {
        return;
    }
    let key = text(payload, "content_key");
    let requested = session.get("content_requested").stringify();
    if key != requested
        && session
            .get("content_superseded")
            .to::<PackedStringArray>()
            .as_slice()
            .contains(&key)
    {
        let label = session.call("label", &[]);
        log(
            "debug",
            "server",
            "late content.ready for a superseded sync ignored",
            vdict! {"user"=>&label,"reported"=>&key},
        );
        return;
    }
    let mut expected = Vec::new();
    let games = obj(server, "games");
    if !requested.is_empty() {
        expected.push(requested);
    } else if let Some(mut manager) = games.clone() {
        let current = if GAME.own(&manager) != 0 {
            manager.call("current_content_key", &[]).stringify()
        } else {
            obj(&manager, "_current").map_or_else(GString::new, |desc| descriptor::key(&desc))
        };
        for name in [current, descriptor::pending(&mut manager)] {
            if !name.is_empty() {
                expected.push(name);
            }
        }
    }
    if !expected.is_empty() && !expected.contains(&key) {
        let label = session.call("label", &[]);
        let names = expected
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        log(
            "warn",
            "server",
            "client reported the wrong content",
            vdict! {"user"=>&label,"reported"=>&key,"expected"=>names},
        );
        reject(
            server,
            &mut session,
            &GString::from("Your game content does not match the server's."),
            None,
        );
        return;
    }
    session.set("content_key", &key.to_variant());
    session.set("content_progress", &1.0f64.to_variant());
    admission::transition(&mut session, 3);
    server.emit_signal("client_state_changed", vslice![session]);
    if !games.is_some_and(|g| whole(&g, "phase") == 1) {
        load(server, &mut session);
    }
}
fn loaded(server: &mut Obj, peer: i64, payload: &VarDictionary) {
    let Some(mut session) = services::session(server, peer, true) else {
        return;
    };
    let game = text(payload, "game");
    if let Some(mut manager) = obj(server, "games")
        && !game.is_empty()
    {
        let info = manager.call("load_info", &[]).to::<VarDictionary>();
        if game != text(&info, "game_id") {
            let name = session.call("label", &[]);
            log(
                "debug",
                "server",
                "late loaded for another game ignored",
                vdict! {"user"=>&name,"loaded"=>&game},
            );
            return;
        }
    }
    if sessions::swapping(server, &session) || !admission::transition(&mut session, 4) {
        return;
    }
    let name = session.call("label", &[]);
    let seconds = session_api::unix() - whole(&session, "connected_at");
    log(
        "info",
        "server",
        "client spawned",
        vdict! {"user"=>&name,"took"=>seconds},
    );
    server.emit_signal("client_state_changed", vslice![session]);
    server.emit_signal("client_spawned", vslice![session]);
    if let Some(mut bus) = obj(server, "events") {
        events::fire(
            &mut bus,
            "client_spawn",
            vdict! {"userid"=>whole(&session,"userid"),"name"=>&session.get("display_name")},
        );
    }
    if let Some(mut chat) = obj(server, "chat") {
        chat.call("greet", vslice![session]);
        chat.call("announce_join", vslice![session]);
    }
    server.call("_wake_from_hibernation", &[]);
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _handshake_challenge(this: Gd<Self>, mut session: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "_handshake_challenge");
        payload(&mut this.upcast(), &mut session)
    }
    #[func(gd_self)]
    fn _handshake_fields(this: Gd<Self>, mut session: Obj) -> VarDictionary {
        fields(&mut this.upcast(), &mut session)
    }
    #[func(gd_self)]
    fn _ticket_nonce_for(_this: Gd<Self>, mut session: Obj) -> GString {
        nonce(&mut session)
    }
    #[func(gd_self)]
    fn _auth_strategy_name(_this: Gd<Self>) -> GString {
        auth(false)
    }
    #[func(gd_self)]
    fn _auth_join_audience(_this: Gd<Self>) -> GString {
        auth(true)
    }
    #[func(gd_self)]
    fn _resend_challenge(this: Gd<Self>, mut session: Obj) {
        let _entered = crate::stock::entered(&this, "_resend_challenge");
        resend(&mut this.upcast(), &mut session)
    }
    #[func(gd_self)]
    fn _join_timeout(this: Gd<Self>, mut session: Obj) {
        let _entered = crate::stock::entered(&this, "_join_timeout");
        timeout(&mut this.upcast(), &mut session)
    }
    #[func(gd_self)]
    fn _on_content_progress(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        if let Some(mut session) = services::session(&this.upcast(), peer_id, true) {
            session.set(
                "content_progress",
                &services::number(&payload, "fraction", 0.)
                    .clamp(0., 1.)
                    .to_variant(),
            );
        }
    }
    #[func(gd_self)]
    fn _on_content_ready(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        ready(&mut this.upcast(), peer_id, &payload)
    }
    #[func(gd_self)]
    fn _on_loaded(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        loaded(&mut this.upcast(), peer_id, &payload)
    }
    #[func(gd_self)]
    fn _send_load_game(this: Gd<Self>, mut session: Obj) {
        let _entered = crate::stock::entered(&this, "_send_load_game");
        load(&mut this.upcast(), &mut session)
    }
    #[func(gd_self)]
    fn _awaits_swap(this: Gd<Self>, session: Obj) -> bool {
        let _entered = crate::stock::entered(&this, "_awaits_swap");
        sessions::swapping(&mut this.upcast(), &session)
    }
    #[func(gd_self)]
    fn kick(
        this: Gd<Self>,
        session: Option<Obj>,
        #[opt(default=&GString::from("Kicked"))] reason: GString,
        #[opt(default=Opt(None::<Obj>))] why: Opt<Option<Obj>>,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "kick");
        let Some(mut session) = session else {
            return fail("invalid", "No such player.", "");
        };
        kick(&mut this.upcast(), &mut session, &reason, why.0.as_ref())
    }
    #[func(gd_self)]
    fn _reject_session(
        this: Gd<Self>,
        mut session: Obj,
        reason: GString,
        #[opt(default=Opt(None::<Obj>))] why: Opt<Option<Obj>>,
    ) {
        let _entered = crate::stock::entered(&this, "_reject_session");
        reject(&mut this.upcast(), &mut session, &reason, why.0.as_ref())
    }
    #[func(gd_self)]
    fn _reject_peer(this: Gd<Self>, peer_id: i64, reason: GString) {
        let _entered = crate::stock::entered(&this, "_reject_peer");
        reject_peer(&mut this.upcast(), peer_id, &reason)
    }
    #[func(gd_self)]
    fn _notify_disconnect(this: Gd<Self>, session: Obj, reason: GString) {
        notify(
            &mut this.upcast(),
            whole(&session, "peer_id"),
            &reason,
            None,
        )
    }
    #[func(gd_self)]
    fn _notify_peer_disconnect(
        this: Gd<Self>,
        peer_id: i64,
        reason: GString,
        #[opt(default=Opt(None::<Obj>))] why: Opt<Option<Obj>>,
    ) {
        let _entered = crate::stock::entered(&this, "_notify_peer_disconnect");
        notify(&mut this.upcast(), peer_id, &reason, why.0.as_ref())
    }
    #[func(gd_self)]
    fn _disconnect_peer(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_disconnect_peer");
        close(&mut this.upcast(), peer_id)
    }
}
