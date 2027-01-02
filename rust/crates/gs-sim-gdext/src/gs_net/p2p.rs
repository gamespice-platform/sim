//! Peer-to-peer membership, signal delivery and host migration. A signaller may emit a
//! message synchronously during join, before the session has entered its joining state.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Node, Time};
use godot::prelude::*;
mod lobby;
mod signals;
type Obj = Gd<Object>;
static SESSION: Stock = Stock::new(
    "gs_p2p_session.gd",
    &["_on_peer_gone", "_settle_host", "note_seen"],
);
static CONFIG: Stock = Stock::new("gs_p2p_config.gd", &["has_relay"]);
fn time() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
fn number(host: &Obj, name: &str) -> i64 {
    host.get(name).try_to().unwrap_or_default()
}
fn result(host: &Obj, value: Variant) -> Variant {
    obj(host, "_result").map_or_else(Variant::nil, |mut factory| {
        factory.call("success", &[value])
    })
}
fn fail(host: &Obj, code: &str, text: &str) -> Variant {
    obj(host, "_result").map_or_else(Variant::nil, |mut factory| {
        factory.call("fail", vslice![code, text])
    })
}
fn seen(session: &Obj, id: &StringName) {
    session.get("_last_seen").call("set", vslice![*id, time()]);
}
fn settle(session: &mut Obj) {
    let Some(mut lobby) = obj(session, "lobby") else {
        return;
    };
    let previous = lobby.get("host_id").to::<StringName>();
    if !previous.is_empty() && lobby::has(&mut lobby, &previous) {
        return;
    }
    let elected = lobby::elect(&mut lobby, &StringName::default());
    if elected == previous {
        return;
    }
    lobby.set("host_id", &elected.to_variant());
    session.emit_signal("host_changed", vslice![previous, elected]);
}
fn notify(session: &mut Obj, lobby: &mut Obj) {
    let ids = lobby::ids(lobby);
    session.emit_signal("membership_changed", &[ids.to_variant()]);
}
fn gone(session: &mut Obj, id: StringName) {
    let (Some(mut lobby), Some(config)) = (obj(session, "lobby"), obj(session, "config")) else {
        return;
    };
    let previous = lobby.get("host_id").to::<StringName>();
    if !lobby::is_host(&mut lobby, &id) || !config.get("migrate_host").booleanize() {
        lobby::remove(&mut lobby, &id);
        notify(session, &mut lobby);
        return;
    }
    let next = lobby::migrate(&mut lobby, &id);
    notify(session, &mut lobby);
    if next.is_empty() {
        let why = fail(session, "state", "everybody has left");
        session.emit_signal("ended", &[why]);
        return;
    }
    // The new host's silence is counted from now, not from when this session began.
    seen(session, &next);
    session.emit_signal("host_changed", vslice![previous, next]);
    if next.to_variant() == session.get("local_id")
        && let Some(mut signaller) = obj(session, "signaller")
    {
        signals::send(
            &mut signaller,
            StringName::default(),
            StringName::from("host"),
            VarDictionary::new(),
        );
    }
}
fn departed(session: &mut Obj, id: StringName) {
    if SESSION.own(session) & 1 != 0 {
        session.call("_on_peer_gone", vslice![id]);
    } else {
        gone(session, id);
    }
}
fn receive(session: &mut Obj, message: VarDictionary) {
    let id = message
        .get("from")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    let kind = message
        .get("kind")
        .map_or_else(String::new, |v| v.stringify().to_string());
    let payload = message
        .get("payload")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    seen(session, &id);
    let Some(mut lobby) = obj(session, "lobby") else {
        return;
    };
    match kind.as_str() {
        "joined" | "present" => {
            let name = payload
                .get("name")
                .map_or_else(|| GString::from(&id), |v| v.stringify());
            let added = lobby::add(&mut lobby, &id, name, time());
            if kind == "joined" && !added {
                return;
            }
            if SESSION.own(session) & 2 != 0 {
                session.call("_settle_host", &[]);
            } else {
                settle(session);
            }
            notify(session, &mut lobby);
        }
        "left" => departed(session, id),
        "host" => {
            if id != lobby::elect(&mut lobby, &StringName::default()) {
                return;
            }
            let previous = lobby.get("host_id").to::<StringName>();
            lobby.set("host_id", &id.to_variant());
            if previous != id {
                session.emit_signal("host_changed", vslice![previous, id]);
            }
        }
        "ready" => lobby::ready(
            &mut lobby,
            &id,
            payload.get("ready").is_none_or(|v| v.booleanize()),
        ),
        _ => {}
    }
}
fn tick(session: &mut Obj) {
    let state = session.get("_state").to::<StringName>();
    let Some(mut config) = obj(session, "config") else {
        return;
    };
    if state == "idle" {
        return;
    }
    let start = number(session, "_started_ms");
    let now = time();
    if state == "joining" && now - start > (num(&config, "connect_timeout_sec") * 1000.) as i64 {
        session.set("_state", &StringName::from("idle").to_variant());
        let relay = if CONFIG.own(&config) != 0 {
            config.call("has_relay", &[]).booleanize()
        } else {
            config.get("relay_servers").booleanize()
        };
        let text = if relay {
            "could not reach the host"
        } else {
            "could not reach the host; no relay is configured, so peers behind strict NAT cannot connect"
        };
        let why = fail(session, "timeout", text);
        session.emit_signal("ended", &[why]);
        return;
    }
    if !config.get("migrate_host").booleanize() {
        return;
    }
    let Some(lobby) = obj(session, "lobby") else {
        return;
    };
    let host = lobby.get("host_id");
    if host == session.get("local_id") {
        return;
    }
    let seen = session
        .get("_last_seen")
        .call("get", &[host.clone(), start.to_variant()])
        .to::<i64>();
    if now - seen > (num(&config, "host_timeout_sec") * 1000.) as i64 {
        departed(session, host.to());
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimP2PSession {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimP2PSession {
    fn process(&mut self, _delta: f64) {
        tick(&mut self.to_gd().upcast());
    }
}
#[godot_api]
impl GSSimP2PSession {
    /// Leaves the signaller (a script's own `leave` included) and closes the transport.
    #[func(gd_self)]
    fn _close_links(this: Gd<Self>) {
        let mut session: Obj = this.upcast();
        if let Some(mut signaller) = obj(&session, "signaller") {
            signaller.call("leave", &[]);
        }
        if let Some(mut peer) = obj(&session, "_peer") {
            peer.call("close", &[]);
            session.set("_peer", &Variant::nil());
        }
    }
    #[func(gd_self)]
    fn _settle_host(this: Gd<Self>) {
        settle(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _on_peer_gone(this: Gd<Self>, id: StringName) {
        gone(&mut this.upcast(), id);
    }
    #[func(gd_self)]
    fn _on_signal(this: Gd<Self>, message: VarDictionary) {
        receive(&mut this.upcast(), message);
    }
    #[func(gd_self)]
    fn note_seen(this: Gd<Self>, id: StringName) {
        seen(&this.upcast(), &id);
    }
    #[func(gd_self)]
    fn _on_signaller_lost(this: Gd<Self>, _reason: GString) {
        // A previously connected peer remains connected after the rendezvous leaves.
        drop(this);
    }
}
