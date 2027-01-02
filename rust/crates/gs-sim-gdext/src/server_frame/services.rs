//! Server control messages and their session effects.
use super::{Obj, boards, nodes::GSSimServerFrameNode, num, whole};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;
static WIRE: Stock = Stock::new(
    "gs_server_wire.gd",
    &["_send_scoreboard", "set_session_background"],
);
static SESSION: Stock = Stock::new("gs_client_session.gd", &["touch"]);
pub(super) fn number(payload: &VarDictionary, key: &str, fallback: f64) -> f64 {
    payload
        .get(key)
        .and_then(|v| {
            v.try_to::<i64>()
                .ok()
                .map(|n| n as f64)
                .or_else(|| v.try_to::<f64>().ok())
        })
        .unwrap_or(fallback)
}
pub(super) fn flag(payload: &VarDictionary, key: &str, fallback: bool) -> bool {
    payload
        .get(key)
        .and_then(|v| v.try_to_relaxed::<bool>().ok())
        .unwrap_or(fallback)
}
pub(super) fn session(server: &Obj, peer: i64, touch: bool) -> Option<Obj> {
    let mut session = server
        .get("_sessions")
        .to::<VarDictionary>()
        .get(peer)?
        .try_to::<Obj>()
        .ok()?;
    if touch {
        if SESSION.own(&session) & 1 != 0 {
            session.call("touch", &[]);
        } else {
            session.set(
                "last_seen_ms",
                &(Time::singleton().get_ticks_msec() as i64).to_variant(),
            )
        }
    }
    Some(session)
}
fn background(server: &Obj, session: &mut Obj, enabled: bool, grace: f64) {
    let cap = obj(server, "_cv_background_grace")
        .map_or(0.0, |mut cv| cv.call("get_float", &[]).to::<f64>());
    let enabled = enabled && cap > 0.0;
    let value = if !enabled {
        0.0
    } else if grace > 0.0 {
        grace.min(cap)
    } else {
        cap
    };
    session.set("backgrounded", &enabled.to_variant());
    session.set("background_grace_sec", &value.to_variant());
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _on_heartbeat(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        let mut server = this.upcast::<Object>();
        let Some(mut session) = session(&server, peer_id, true) else {
            return;
        };
        if session.get("backgrounded").booleanize() {
            session.set("backgrounded", &false.to_variant());
            session.set("background_grace_sec", &0.0.to_variant())
        }
        let ms = num(&server, "_frame_ms");
        let frame = vdict! {"fps"=>if ms>0.0{(10000.0/ms).round()/10.0}else{0.0},"var_ms"=>(num(&server,"_frame_dev_ms")*100.0).round()/100.0,"tick"=>obj(&server,"config").map_or(0,|config|whole(&config,"tickrate"))};
        let body = vdict! {"t"=>number(&payload,"t",0.0) as i64,"sv"=>&frame};
        super::packets::send(
            &mut server,
            peer_id,
            &StringName::from("heartbeat.ack"),
            body,
            1,
        );
    }
    #[func(gd_self)]
    fn _on_ping(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        let server = this.upcast::<Object>();
        let Some(mut session) = session(&server, peer_id, true) else {
            return;
        };
        let ms = number(&payload, "ms", 0.0) as i64;
        let limit = obj(&server, "console").map_or(60000, |mut console| {
            console
                .call("get_int", vslice!["sv_max_ping_report", 60000i64])
                .to::<i64>()
        });
        if ms < 0 || (limit > 0 && ms > limit) {
            if !session.get("ping_refusal_logged").booleanize() {
                session.set("ping_refusal_logged", &true.to_variant());
                crate::log_line::line(
                    "error",
                    "server",
                    "ping report refused: outside 0 to sv_max_ping_report",
                    &vdict! {"peer"=>peer_id,"ms"=>ms,"sv_max_ping_report"=>limit},
                );
            }
            return;
        }
        session.set("ping_ms", &ms.to_variant());
    }
    #[func(gd_self)]
    fn _on_visibility(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        let mut server = this.upcast::<Object>();
        let Some(mut session) = session(&server, peer_id, true) else {
            return;
        };
        let enabled = !flag(&payload, "visible", true);
        let grace = number(&payload, "grace", 0.0);
        if WIRE.own(&server) & 2 != 0 {
            server.call("set_session_background", vslice![session, enabled, grace]);
        } else {
            background(&server, &mut session, enabled, grace)
        }
    }
    #[func(gd_self)]
    fn set_session_background(
        this: Gd<Self>,
        session: Option<Obj>,
        backgrounded: bool,
        #[opt(default = 0.0)] requested_grace_sec: f64,
    ) {
        if let Some(mut session) = session {
            background(
                &this.upcast(),
                &mut session,
                backgrounded,
                requested_grace_sec,
            )
        }
    }
    #[func(gd_self)]
    fn _on_scoreboard_want(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        let mut server = this.upcast::<Object>();
        let Some(mut session) = session(&server, peer_id, false) else {
            return;
        };
        if payload.contains_key("paged") {
            session.set(
                "scoreboard_paged",
                &flag(&payload, "paged", false).to_variant(),
            )
        }
        if !flag(&payload, "once", false) {
            let open = flag(&payload, "open", false);
            session.set("wants_scoreboard", &open.to_variant());
            if !open {
                return;
            }
        }
        if WIRE.own(&server) & 1 != 0 {
            server.call("_send_scoreboard", vslice![session]);
        } else {
            boards::publish(&mut server, &session, true)
        }
    }
    #[func(gd_self)]
    fn _send_scoreboard(this: Gd<Self>, session: Obj, #[opt(default = true)] bump: bool) {
        boards::publish(&mut this.upcast(), &session, bump)
    }
    #[func(gd_self)]
    fn _send_scoreboard_pages(this: Gd<Self>, session: Obj) {
        let mut server = this.upcast::<Object>();
        let seq = whole(&server, "_scoreboard_seq");
        let kind = StringName::from("scoreboard");
        let peer = whole(&session, "peer_id");
        for page in boards::pages(&mut server, Some(&session), seq).iter_shared() {
            super::packets::send(&mut server, peer, &kind, page, 1);
        }
    }
    #[func(gd_self)]
    fn _on_chat_submit(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        let server = this.upcast::<Object>();
        let Some(mut chat) = obj(&server, "chat") else {
            return;
        };
        let Some(session) = session(&server, peer_id, true) else {
            return;
        };
        let message = payload
            .get("text")
            .filter(|v| matches!(v.get_type(), VariantType::STRING | VariantType::STRING_NAME))
            .map_or_else(GString::new, |v| v.stringify());
        super::chat::handle(&mut chat, session, message, flag(&payload, "team", false));
    }
}
