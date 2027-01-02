//! DQP1 uses a fixed little-endian header. A request is never inflated or reassembled.
//! Only the response is optionally compressed, before splitting into bounded datagrams.
use super::*;
use godot::classes::{Json, Script};
use godot::global::Error;

const HEAD: usize = 26;
const LIMIT: usize = 1174;
const FRAGMENTS: usize = 16;
static HOST: Stock = Stock::new(
    "gs_query_server.gd",
    &["handle_datagram", "is_answering", "_answer", "_build_body"],
);
pub(super) fn claims(data: &PackedByteArray) -> bool {
    data.len() >= HEAD && data.as_slice().starts_with(b"DQP1")
}
pub(crate) fn json(text: &GString) -> Variant {
    let mut json = Json::new_gd();
    if json.parse(text) == Error::OK {
        json.get_data()
    } else {
        Variant::nil()
    }
}
fn bytes(body: &VarDictionary) -> PackedByteArray {
    PackedByteArray::from(Json::stringify(&body.to_variant()).to_string().as_bytes())
}
fn encode(body: &VarDictionary, allows: bool) -> (PackedByteArray, i64) {
    let raw = bytes(body);
    if allows && raw.len() > LIMIT {
        let packed = raw
            .to_variant()
            .call("compress", vslice![3i64])
            .to::<PackedByteArray>();
        if !packed.is_empty() && packed.len() < raw.len() {
            return (packed, 1);
        }
    }
    (raw, 0)
}
fn build(
    kind: i64,
    txn: i64,
    challenge: i64,
    payload: &PackedByteArray,
    mut flags: i64,
    id: i64,
) -> Packets {
    let mut out = Packets::new();
    let total = payload.len().div_ceil(LIMIT).clamp(1, FRAGMENTS);
    if total > 1 {
        flags |= 2;
    }
    for index in 0..total {
        let mut packet = Vec::with_capacity(HEAD + LIMIT.min(payload.len()));
        packet.extend_from_slice(b"DQP1");
        packet.push(kind as u8);
        packet.push(flags as u8);
        packet.extend_from_slice(&(txn as u32).to_le_bytes());
        packet.extend_from_slice(&(id as u32).to_le_bytes());
        packet.extend_from_slice(&(total as u16).to_le_bytes());
        packet.extend_from_slice(&(index as u16).to_le_bytes());
        packet.extend_from_slice(&challenge.to_le_bytes());
        let start = index * LIMIT;
        packet.extend_from_slice(&payload.as_slice()[start..(start + LIMIT).min(payload.len())]);
        out.push(&PackedByteArray::from(packet));
    }
    out
}
fn error(txn: i64, code: &str, reason: &str) -> Packets {
    build(
        0x83,
        txn,
        0,
        &bytes(&vdict! {"code"=>code,"error"=>reason}),
        0,
        0,
    )
}
fn challenge(txn: i64, cookie: i64) -> Packets {
    build(0x82, txn, cookie, &PackedByteArray::new(), 0, 0)
}
pub(crate) fn parse(
    data: &PackedByteArray,
    request: bool,
) -> Result<VarDictionary, (&'static str, String)> {
    if !claims(data) {
        return Err(("parse", "Not a dot query packet.".into()));
    }
    let raw = data.as_slice();
    let (kind, flags) = (raw[4], raw[5]);
    if request && kind & 128 != 0 {
        return Err(("invalid", "That is a response, not a request.".into()));
    }
    if flags & 1 != 0 && kind & 128 == 0 {
        return Err(("invalid", "Requests are not compressed.".into()));
    }
    let mut payload = PackedByteArray::from(&raw[HEAD..]);
    let fragment = flags & 2 != 0;
    if !fragment && flags & 1 != 0 && !payload.is_empty() {
        payload = payload
            .to_variant()
            .call("decompress_dynamic", vslice![1i64 << 20, 3i64])
            .to();
        if payload.is_empty() {
            return Err(("parse", "Could not decompress the payload.".into()));
        }
    }
    let mut out = vdict! {
        "type"=>i64::from(kind),"flags"=>i64::from(flags),
        "txn"=>i64::from(u32::from_le_bytes(raw[6..10].try_into().unwrap())),
        "response_id"=>i64::from(u32::from_le_bytes(raw[10..14].try_into().unwrap())),
        "fragment_count"=>i64::from(u16::from_le_bytes(raw[14..16].try_into().unwrap())),
        "fragment_index"=>i64::from(u16::from_le_bytes(raw[16..18].try_into().unwrap())),
        "challenge"=>i64::from_le_bytes(raw[18..26].try_into().unwrap()),
        "payload"=>&payload.clone()
    };
    let mut body = VarDictionary::new();
    if !payload.is_empty() && !fragment {
        if let Ok(parsed) = json(&payload.get_string_from_utf8()).try_to() {
            body = parsed;
        } else {
            out.set("body_error", "payload is not a JSON object");
        }
    }
    out.set("body", &body);
    Ok(out)
}
fn check(packet: &VarDictionary) -> Result<i64, (&'static str, String)> {
    let kind = packet.get("type").map_or(0, |v| v.to::<i64>());
    if kind & 128 != 0 {
        return Err(("invalid", "That is a response, not a request.".into()));
    }
    if !(1..=3).contains(&kind) {
        return Err(("version", format!("Unknown request type {kind}.")));
    }
    if packet
        .get("fragment_count")
        .is_some_and(|v| v.to::<i64>() != 1)
    {
        return Err(("invalid", "Requests are never fragmented.".into()));
    }
    Ok(kind)
}
fn result(answer: Result<Variant, (&'static str, String)>) -> Variant {
    let Ok(mut factory) =
        godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_result.gd")
    else {
        return Variant::nil();
    };
    match answer {
        Ok(value) => factory.call("success", &[value]),
        Err((code, message)) => factory.call("fail", vslice![code, message]),
    }
}
pub(super) fn body(
    host: &mut Obj,
    request: &VarDictionary,
    sections: PackedStringArray,
) -> VarDictionary {
    if HOST.own(host) & 8 != 0 {
        host.call("_build_body", vslice![*request, sections]).to()
    } else {
        source::body(host, request, sections)
    }
}
fn answer(host: &mut Obj, packet: VarDictionary, address: GString, txn: i64) -> Packets {
    let request = packet.at("body").to::<VarDictionary>();
    let sections = source::sections(&request);
    let body = body(host, &request, sections.clone());
    let (payload, flags) = encode(&body, packet.at("flags").to::<i64>() & 4 != 0);
    if payload.len() > FRAGMENTS * LIMIT {
        bump(host, "_refused");
        let reason = format!(
            "Response too large ({} bytes, limit {}). Ask for fewer sections.",
            payload.len(),
            FRAGMENTS * LIMIT
        );
        return error(txn, "quota", &reason);
    }
    let id = bump(host, "_next_response_id");
    bump(host, "_answered");
    source::note(host);
    host.emit_signal("query_answered", vslice![address, sections]);
    build(0x81, txn, packet.at("challenge").to(), &payload, flags, id)
}
pub(super) fn enabled(host: &mut Obj) -> bool {
    if HOST.own(host) & 2 != 0 {
        host.call("is_answering", &[]).booleanize()
    } else {
        answering(host, "sv_query")
    }
}
pub(super) fn request(
    host: &mut Obj,
    data: PackedByteArray,
    address: GString,
    port: i64,
) -> Packets {
    if a2s::claims(&data)
        && let Some(mut side) = obj(host, "_a2s")
    {
        return a2s::handle(&mut side, data, address, port);
    }
    if !enabled(host) {
        return Packets::new();
    }
    if data.len() > 1024 {
        bump(host, "_refused");
        return Packets::new();
    }
    if !claims(&data) || !credits(host, &address) {
        return Packets::new();
    }
    let Ok(packet) = parse(&data, true) else {
        return Packets::new();
    };
    let Ok(kind) = check(&packet) else {
        return Packets::new();
    };
    let txn = packet.at("txn").to::<i64>();
    if kind == 3 {
        return build(0x84, txn, 0, &PackedByteArray::new(), 0, 0);
    }
    if kind == 2 || !admission::valid(host, &address, port, packet.at("challenge").to(), 8) {
        bump(host, "_challenged");
        return challenge(txn, admission::challenge(host, &address, port, 8));
    }
    if HOST.own(host) & 4 != 0 {
        host.call("_answer", vslice![packet, address, txn]).to()
    } else {
        answer(host, packet, address, txn)
    }
}
pub(super) fn handle(
    host: &mut Obj,
    data: PackedByteArray,
    address: GString,
    port: i64,
) -> Packets {
    if HOST.own(host) & 1 != 0 {
        host.call("handle_datagram", vslice![data, address, port])
            .to()
    } else {
        request(host, data, address, port)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimQueryProtocol {}
#[godot_api]
impl GSSimQueryProtocol {
    #[func]
    fn looks_like_dqp(data: PackedByteArray) -> bool {
        claims(&data)
    }
    #[func]
    fn json_or_null(text: GString) -> Variant {
        json(&text)
    }
    #[func]
    fn parse(data: PackedByteArray) -> Variant {
        result(parse(&data, false).map(|v| v.to_variant()))
    }
    #[func]
    fn parse_request(data: PackedByteArray) -> Variant {
        result(parse(&data, true).map(|v| v.to_variant()))
    }
    #[func]
    fn check_request(packet: VarDictionary) -> Variant {
        result(check(&packet).map(|v| v.to_variant()))
    }
    #[func]
    fn encode_body(body: VarDictionary, allow_gzip: bool) -> VarArray {
        let (payload, flags) = encode(&body, allow_gzip);
        varray![&payload, flags]
    }
    #[func]
    fn build(
        kind: i64,
        txn: i64,
        cookie: i64,
        payload: PackedByteArray,
        #[opt(default = 0)] flags: i64,
        #[opt(default = 0)] response_id: i64,
    ) -> Packets {
        build(kind, txn, cookie, &payload, flags, response_id)
    }
    #[func]
    fn build_error(txn: i64, code: GString, message: GString) -> Packets {
        error(txn, &code.to_string(), &message.to_string())
    }
    #[func]
    fn build_challenge(txn: i64, cookie: i64) -> Packets {
        challenge(txn, cookie)
    }
}
#[godot_api(secondary)]
impl GSSimQueryServer {
    #[func(gd_self)]
    fn _answer(this: Gd<Self>, packet: VarDictionary, address: GString, txn: i64) -> Packets {
        answer(&mut this.upcast(), packet, address, txn)
    }
    #[func(gd_self)]
    fn _build_body(
        this: Gd<Self>,
        request: VarDictionary,
        sections: PackedStringArray,
    ) -> VarDictionary {
        source::body(&mut this.upcast(), &request, sections)
    }
    #[func]
    fn _requested_sections(request: VarDictionary) -> PackedStringArray {
        source::sections(&request)
    }
}
