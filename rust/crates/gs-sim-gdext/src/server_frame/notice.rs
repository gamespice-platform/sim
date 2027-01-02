// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    Obj,
    nodes::GSSimServerFrameNode,
    num,
    packets::{self, GSSimServerClientLink},
    sessions, whole,
};
use crate::stock::Stock;
use godot::classes::{Node, RefCounted, Script};
use godot::prelude::*;
static WIRE: Stock = Stock::new("gs_server_wire.gd", &["_put_notice"]);
static NOTICE: Stock = Stock::new("gs_notice.gd", &["to_wire", "is_empty"]);
thread_local! {
 static TYPE:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/net/gs_notice.gd").ok();
}
fn plain(v: &Variant, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match v.get_type() {
        VariantType::NIL
        | VariantType::BOOL
        | VariantType::INT
        | VariantType::FLOAT
        | VariantType::STRING
        | VariantType::STRING_NAME => true,
        VariantType::ARRAY => v
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
            .all(|v| plain(&v, depth + 1)),
        VariantType::DICTIONARY => {
            v.to::<godot::builtin::AnyDictionary>()
                .iter_shared()
                .all(|(k, v)| {
                    matches!(
                        k.get_type(),
                        VariantType::STRING | VariantType::STRING_NAME | VariantType::INT
                    ) && plain(&v, depth + 1)
                })
        }
        _ => false,
    }
}
fn clipped(script: &mut Obj, key: &str, text: &str, limit: i64) -> GString {
    let chars = text.chars().count() as i64;
    if limit > 0 && chars > limit {
        script.call("_report", vslice![key, limit, chars]);
        return GString::from(&text.chars().take(limit as usize).collect::<String>());
    }
    GString::from(text)
}
fn bounded(script: &mut Obj, raw: &VarDictionary) -> VarDictionary {
    let mut out = VarDictionary::new();
    let limit = whole(script, "max_id");
    for key in ["cue", "topic"] {
        if let Some(value) = raw
            .get(key)
            .filter(|v| matches!(v.get_type(), VariantType::STRING | VariantType::STRING_NAME))
        {
            let text = value.stringify().to_string();
            let field = clipped(
                script,
                "sv_notice_max_id",
                text.trim_matches(|c: char| c <= ' '),
                limit,
            );
            if !field.is_empty() {
                out.set(key, &field)
            }
        }
    }
    if let Some(value) = raw
        .get("text")
        .filter(|v| v.get_type() == VariantType::STRING)
    {
        let max = whole(script, "max_text");
        let raw = value.stringify();
        let n = raw.to_string().chars().count() as i64;
        if max > 0 && n > max {
            script.call("_report", vslice!["sv_notice_max_text", max, n]);
        }
        let text = super::chat::clean(&raw, max);
        if !text.is_empty() {
            out.set("text", &text)
        }
    }
    let seconds = super::services::number(raw, "seconds", -1.0);
    let max = num(script, "max_seconds");
    if seconds.is_finite() && seconds >= 0.0 {
        if max > 0.0 && seconds > max {
            let message = format!(
                "countdown of {} s refused, it is past max_seconds ({}); the notice has no countdown.",
                seconds.to_variant().stringify(),
                max.to_variant().stringify()
            );
            crate::log_line::line("warn", "notice", &message, &VarDictionary::new());
        } else {
            out.set("seconds", seconds)
        }
    }
    if let Some(data) = raw
        .get("data")
        .filter(|v| v.get_type() == VariantType::DICTIONARY && v.booleanize() && plain(v, 0))
    {
        let size = godot::global::var_to_bytes(&data).len() as i64;
        let max = whole(script, "max_data_bytes");
        if max > 0 && size > max {
            script.call("_report", vslice!["sv_notice_max_data_bytes", max, size]);
        } else {
            out.set("data", &data.to::<VarDictionary>().duplicate_deep())
        }
    }
    out
}
pub(crate) fn decode(payload: Variant) -> Option<Obj> {
    let mut script = TYPE.with(|s| s.clone())?;
    let mut notice = script.call("new", &[]).try_to::<Obj>().ok()?;
    let Ok(raw) = payload.try_to::<VarDictionary>() else {
        return Some(notice);
    };
    for (key, value) in bounded(&mut script.upcast(), &raw).iter_shared() {
        let field = StringName::from(&key.stringify());
        if matches!(field.to_string().as_str(), "cue" | "topic") {
            notice.set(&field, &StringName::from(&value.stringify()).to_variant());
        } else {
            notice.set(&field, &value)
        }
    }
    Some(notice)
}
fn empty(notice: &mut Obj) -> bool {
    if NOTICE.own(notice) & 2 != 0 {
        return notice.call("is_empty", &[]).booleanize();
    }
    !notice.get("cue").booleanize()
        && !notice.get("topic").booleanize()
        && !notice.get("text").booleanize()
        && num(notice, "seconds") < 0.0
        && !notice.get("data").booleanize()
}
fn wire(notice: &mut Obj) -> VarDictionary {
    if NOTICE.own(notice) & 1 != 0 {
        return notice.call("to_wire", &[]).to();
    }
    let Some(script) = notice.get_script() else {
        return VarDictionary::new();
    };
    let raw = vdict! {"cue"=>&notice.get("cue"),"text"=>&notice.get("text"),"seconds"=>&notice.get("seconds"),"topic"=>&notice.get("topic"),"data"=>&notice.get("data")};
    bounded(&mut script.upcast(), &raw)
}
fn send(server: &mut Obj, session: &Obj, payload: VarDictionary) -> bool {
    if session.get("local").booleanize() || matches!(whole(session, "state"), 5 | 6) {
        return false;
    }
    let peer = whole(session, "peer_id");
    if peer <= 0
        || !server
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|n| n.get_multiplayer())
            .is_some_and(|api| {
                api.has_multiplayer_peer() && api.get_peers().as_slice().contains(&(peer as i32))
            })
    {
        return false;
    }
    packets::send(server, peer, &StringName::from("notice"), payload, 2)
}
fn put(server: &mut Obj, session: &Obj, payload: VarDictionary) -> bool {
    if WIRE.own(server) & 1 != 0 {
        server
            .call("_put_notice", vslice![*session, payload])
            .booleanize()
    } else {
        send(server, session, payload)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimServerNotice {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimServerNotice {
    #[func]
    fn decode(payload: Variant) -> Option<Obj> {
        decode(payload)
    }
    #[func(gd_self)]
    fn to_wire(this: Gd<Self>) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "to_wire");
        wire(&mut this.upcast())
    }
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    pub(crate) fn broadcast_notice(this: Gd<Self>, notice: Option<Obj>) -> i64 {
        let Some(mut notice) = notice else { return 0 };
        if empty(&mut notice) {
            return 0;
        }
        let mut server = this.upcast::<Object>();
        let payload = wire(&mut notice);
        let mut sent = 0i64;
        for session in sessions::sessions(&mut server, true) {
            if put(&mut server, &session, payload.clone()) {
                sent += 1
            }
        }
        crate::log_line::line(
            "debug",
            "server",
            "notice",
            &vdict! {"cue"=>&notice.get("cue").stringify(),"topic"=>&notice.get("topic").stringify(),"seconds"=>&notice.get("seconds"),"text"=>&notice.get("text"),"recipients"=>sent},
        );
        server.emit_signal("notice_sent", vslice![notice, sent]);
        sent
    }
    #[func(gd_self)]
    fn send_notice(this: Gd<Self>, session: Option<Obj>, notice: Option<Obj>) -> bool {
        let (Some(session), Some(mut notice)) = (session, notice) else {
            return false;
        };
        if empty(&mut notice) || whole(&session, "state") != 4 {
            return false;
        }
        let mut server = this.upcast::<Object>();
        let ok = put(&mut server, &session, wire(&mut notice));
        if ok {
            server.emit_signal("notice_sent", vslice![notice, 1i64]);
        }
        ok
    }
    #[func(gd_self)]
    fn _put_notice(this: Gd<Self>, session: Option<Obj>, payload: VarDictionary) -> bool {
        session.is_some_and(|session| send(&mut this.upcast(), &session, payload))
    }
}
#[godot_api(secondary)]
impl GSSimServerClientLink {
    #[func(gd_self)]
    fn _on_notice(this: Gd<Self>, _peer_id: i64, payload: VarDictionary) {
        let Some(mut notice) = decode(payload.to_variant()) else {
            return;
        };
        if empty(&mut notice) {
            return;
        }
        let mut link = this.upcast::<Object>();
        link.set("last_notice", &notice.to_variant());
        let described = notice
            .call("describe", &[])
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        crate::log_line::line("debug", "client", "notice", &described);
        link.emit_signal("notice_received", vslice![notice]);
    }
}
