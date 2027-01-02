//! Profile messages use a bounded native-data JSON envelope. Validate the
//! variant tree before handing it to Godot's native-data decoder.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::obj;
use crate::net_bits::stream::write_text;
use crate::net_glue::{fail, fail_with, flag, success, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
static WIRE: Stock = Stock::new(
    "gs_net_profile_message.gd",
    &[
        "_type_name",
        "type_name",
        "_write",
        "write",
        "_read",
        "read",
    ],
);
static LINK: Stock = Stock::new(
    "gs_net_profile_link.gd",
    &[
        "_on_request",
        "_on_row",
        "_on_reply",
        "handle_from_peer",
        "_send_row",
    ],
);
fn tag(message: &Obj, mask: u32) -> Option<i64> {
    if !WIRE.extends(message) || WIRE.own(message) & mask != 0 {
        return None;
    }
    Some(whole(message, "_profile_tag"))
}
pub(crate) fn name(message: &Obj) -> Option<&'static str> {
    match tag(message, 3)? {
        1 => Some("profile.request"),
        2 => Some("profile.row"),
        3 => Some("profile.reply"),
        _ => None,
    }
}
fn bound(link: &Obj, tag: i64) -> i64 {
    let maximum = whole(
        link,
        if tag == 1 {
            "max_request_bytes"
        } else {
            "max_row_bytes"
        },
    );
    if maximum > 0 { maximum } else { 1 << 22 }
}
fn maximum(message: &Obj, tag: i64) -> i64 {
    if tag == 3 {
        return 256;
    }
    obj(message, "_profile_link").map_or(1 << 22, |script| bound(&script, tag))
}
pub(crate) fn write(message: &Obj, w: &mut Writer, mask: u32) -> bool {
    let Some(tag) = tag(message, mask) else {
        return false;
    };
    if tag == 3 {
        w.write_bits(i64::from(flag(message, "ok")), 1);
    }
    let text = message
        .get(if tag == 3 { "text" } else { "body" })
        .stringify();
    write_text(w, &text.to_string(), maximum(message, tag));
    true
}
pub(crate) fn read(message: &mut Obj, r: &mut Reader, mask: u32) -> bool {
    let Some(tag) = tag(message, mask) else {
        return false;
    };
    if tag == 3 {
        message.set("ok", &(r.read_bits(1) != 0).to_variant());
    }
    let text = PackedByteArray::from(r.read_bytes(maximum(message, tag))).get_string_from_utf8();
    message.set(if tag == 3 { "text" } else { "body" }, &text.to_variant());
    true
}
fn plain(value: &Variant, depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    if value.is_nil() || value.try_to::<bool>().is_ok() {
        return true;
    }
    if let Ok(text) = value.try_to::<GString>() {
        let text = text.to_string();
        return ["s:", "i:", "f:"]
            .iter()
            .any(|prefix| text.starts_with(prefix));
    }
    if let Ok(rows) = value.try_to::<AnyArray>() {
        return rows.iter_shared().all(|v| plain(&v, depth + 1));
    }
    let Ok(fields) = value.try_to::<AnyDictionary>() else {
        return false;
    };
    if fields.len() != 2
        || fields
            .get("type")
            .is_none_or(|v| v.stringify() != "Dictionary")
    {
        return false;
    }
    let Some(args) = fields.get("args") else {
        return false;
    };
    args.try_to::<AnyArray>()
        .is_ok_and(|rows| rows.len() % 2 == 0 && plain(&args, depth + 1))
}
fn encode(data: &VarDictionary) -> GString {
    Json::stringify(&Json::from_native(&data.to_variant()))
}
fn decode(result: &mut Obj, body: &GString) -> Variant {
    let mut json = Json::new_gd();
    if json.parse(body) != godot::global::Error::OK {
        return fail(
            result,
            &"invalid".to_variant(),
            "profile message is not JSON",
        );
    }
    let parsed = json.get_data();
    if parsed.try_to::<AnyDictionary>().is_err() || !plain(&parsed, 0) {
        return fail(
            result,
            &"invalid".to_variant(),
            "profile message is not an encoded dictionary",
        );
    }
    let native = Json::to_native(&parsed);
    if native.try_to::<AnyDictionary>().is_err() {
        return fail(
            result,
            &"invalid".to_variant(),
            "profile message is not a dictionary",
        );
    }
    success(result, &native)
}
fn send(link: &Obj, peer: i64, field: &str, body: &GString, ok: bool) -> Variant {
    let Some(mut manager) = obj(link, "manager") else {
        return Variant::nil();
    };
    let Some(mut factory) = obj(link, field) else {
        return Variant::nil();
    };
    let Ok(mut message) = factory.call("new", &[]).try_to::<Obj>() else {
        return Variant::nil();
    };
    if field == "ReplyMessage" {
        message.set("ok", &ok.to_variant());
        message.set("text", &body.to_variant());
    } else {
        message.set("body", &body.to_variant());
    }
    crate::gs_net::game_runtime::layers::send(&mut manager, message, peer)
}
fn submit(link: &Obj, request: &VarDictionary) -> Variant {
    let Some(mut result) = obj(link, "_profile_result") else {
        return Variant::nil();
    };
    if obj(link, "manager").is_some_and(|m| flag(&m, "is_server")) {
        let Some(mut runtime) = obj(link, "runtime") else {
            return Variant::nil();
        };
        return runtime.call("handle_request", vslice![link.get("local_actor"), *request]);
    }
    let body = encode(request);
    let size = body.to_string().len() as i64;
    let max = bound(link, 1);
    if size > max {
        return fail_with(
            &mut result,
            &"invalid".to_variant(),
            "profile request too large (max_request_bytes, 0 = unlimited)",
            &format!("{size} > {max}"),
        );
    }
    let sent = send(link, 1, "RequestMessage", &body, true);
    if sent.try_to::<Obj>().is_ok_and(|s| flag(&s, "ok")) {
        success(&mut result, &true.to_variant())
    } else {
        sent
    }
}
fn log(level: &str, text: &str, fields: VarDictionary) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call(level, vslice!["profile", text, fields]);
    }
}
fn bad_row(result: &Variant) {
    let why = result
        .try_to::<Obj>()
        .ok()
        .and_then(|result| obj(&result, "error"))
        .map_or_else(Variant::nil, |error| error.get("message"));
    log("warn", "bad profile row", vdict! { "why" => &why });
}
fn send_row(link: &Obj, peer: i64, data: &VarDictionary) {
    let body = encode(data);
    let size = body.to_string().len() as i64;
    if size > bound(link, 2) {
        log(
            "error",
            "profile row not sent: too large (raise max_row_bytes, 0 = unlimited)",
            vdict! { "bytes" => size, "max_row_bytes" => &link.get("max_row_bytes"), "peer" => peer },
        );
        return;
    }
    send(link, peer, "RowMessage", &body, true);
}
fn from_peer(link: &Obj, peer: i64, body: &GString) -> Variant {
    let Some(mut result) = obj(link, "_profile_result") else {
        return Variant::nil();
    };
    let mut answer = decode(&mut result, body);
    if let Some(value) = answer.try_to::<Obj>().ok().filter(|s| flag(s, "ok"))
        && let Some(mut runtime) = obj(link, "runtime")
    {
        let actor = link
            .get("actor_of")
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid)
            .map_or_else(|| peer.to_variant(), |c| c.call(vslice![peer]));
        answer = runtime.call("handle_request", vslice![actor, value.get("value")]);
    }
    if let Ok(res) = answer.try_to::<Obj>() {
        let ok = flag(&res, "ok");
        let text = obj(&res, "error")
            .map_or_else(|| GString::from("ok"), |e| e.get("message").stringify());
        send(link, peer, "ReplyMessage", &text, ok);
    }
    answer
}
fn receive(link: &mut Obj, packet: &Obj, tag: i64) {
    let Some(manager) = obj(link, "manager") else {
        return;
    };
    match tag {
        1 if flag(&manager, "is_server") => {
            let peer = whole(packet, "sender_peer_id");
            let body = packet.get("body").stringify();
            if LINK.own(link) & 8 != 0 {
                link.call("handle_from_peer", vslice![peer, body]);
            } else {
                from_peer(link, peer, &body);
            }
        }
        2 if !flag(&manager, "is_server") => {
            let Some(mut result) = obj(link, "_profile_result") else {
                return;
            };
            let outcome = decode(&mut result, &packet.get("body").stringify());
            let Some(value) = outcome.try_to::<Obj>().ok().filter(|v| flag(v, "ok")) else {
                bad_row(&outcome);
                return;
            };
            if let Some(mut runtime) = obj(link, "runtime") {
                let applied = runtime.call("apply_row", vslice![value.get("value")]);
                if applied.try_to::<Obj>().is_ok_and(|a| !flag(&a, "ok")) {
                    bad_row(&applied);
                }
            }
        }
        3 => {
            link.emit_signal("reply", vslice![packet.get("ok"), packet.get("text")]);
        }
        _ => {}
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let Some(mut link) = handler.object().filter(|m| LINK.extends(m)) else {
        return false;
    };
    let Ok(packet) = message.try_to::<Obj>() else {
        return false;
    };
    let Some(kind) = tag(&packet, 3) else {
        return false;
    };
    let Some(method) = handler.method_name() else {
        return false;
    };
    let expected = match kind {
        1 => "_on_request",
        2 => "_on_row",
        3 => "_on_reply",
        _ => return false,
    };
    if method != expected || LINK.own(&link) & (1 << (kind - 1)) != 0 {
        return false;
    }
    receive(&mut link, &packet, kind);
    true
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetProfileLink {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetProfileLink {
    #[func(gd_self)]
    fn submit(this: Gd<Self>, req: VarDictionary) -> Variant {
        submit(&this.upcast(), &req)
    }
    #[func(gd_self)]
    fn handle_from_peer(this: Gd<Self>, peer_id: i64, body: GString) -> Variant {
        from_peer(&this.upcast(), peer_id, &body)
    }
    #[func(gd_self)]
    fn _send_row(this: Gd<Self>, peer_id: i64, row: VarDictionary) {
        send_row(&this.upcast(), peer_id, &row);
    }
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        receive(&mut this.upcast(), &message, 1);
    }
    #[func(gd_self)]
    fn _on_row(this: Gd<Self>, message: Obj) {
        receive(&mut this.upcast(), &message, 2);
    }
    #[func(gd_self)]
    fn _on_reply(this: Gd<Self>, message: Obj) {
        receive(&mut this.upcast(), &message, 3);
    }
    #[func]
    fn encode_body(data: VarDictionary) -> GString {
        encode(&data)
    }
    #[func]
    fn decode_profile_body(body: GString, result: Obj) -> Variant {
        decode(&mut result.clone(), &body)
    }
    #[func]
    fn _plain(value: Variant, depth: i64) -> bool {
        plain(&value, depth.max(0) as usize)
    }
    #[func(gd_self)]
    fn _broadcast_row(this: Gd<Self>, row: VarDictionary) {
        send_row(&this.upcast(), 0, &row);
    }
}
