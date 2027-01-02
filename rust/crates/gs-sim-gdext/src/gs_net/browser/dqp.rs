//! DQP responses share the server codec. Fragment assembly is scoped to one
//! response id and only decodes JSON after all indexed pieces arrive.
use super::{Obj, fail, success};
use crate::gs_net::query::dqp as wire;
use godot::{builtin::AnyArray, classes::Json, prelude::*};
pub(super) fn request(
    kind: i64,
    txn: i64,
    cookie: i64,
    body: &VarDictionary,
    gzip: bool,
) -> PackedByteArray {
    let mut bytes = Vec::with_capacity(26);
    bytes.extend_from_slice(b"DQP1");
    bytes.push(kind as u8);
    bytes.push(if gzip { 4 } else { 0 });
    bytes.extend_from_slice(&(txn as u32).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&cookie.to_le_bytes());
    if !body.is_empty() {
        bytes.extend_from_slice(Json::stringify(&body.to_variant()).to_string().as_bytes());
    }
    PackedByteArray::from(bytes)
}
pub(super) fn parse(bytes: &PackedByteArray) -> Result<VarDictionary, (&'static str, String)> {
    let packet = wire::parse(bytes, false)?;
    if packet.at("type").to::<i64>() & 128 == 0 {
        return Err(("invalid", "That is a request, not a response.".into()));
    }
    Ok(packet)
}
pub(super) fn error(body: &VarDictionary) -> Option<Obj> {
    let code = body
        .get("code")
        .map_or_else(|| "invalid".into(), |v| v.stringify().to_string());
    let message = body.get("error").map_or_else(
        || "The server refused the query.".into(),
        |v| v.stringify().to_string(),
    );
    fail(&code, &message, "")
}
pub(super) fn reassemble(packets: AnyArray) -> Option<Obj> {
    if packets.is_empty() {
        return fail("parse", "No fragments.", "");
    }
    let first = packets.at(0).to::<PackedByteArray>();
    let head = first.as_slice();
    if head.len() < 26 || !head.starts_with(b"DQP1") {
        return fail("parse", "Not a dot query packet.", "");
    }
    let total = usize::from(u16::from_le_bytes([head[14], head[15]]));
    if total <= 1 {
        return match parse(&first) {
            Ok(packet) => success(packet.at("body")),
            Err((code, why)) => fail(code, &why, ""),
        };
    }
    if total > 16 {
        return fail(
            "invalid",
            &format!("A response claimed {total} fragments; the ceiling is 16."),
            "",
        );
    }
    let mut chunks = vec![None; total];
    let mut flags = 0;
    for value in packets.iter_shared() {
        let Ok(bytes) = value.try_to::<PackedByteArray>() else {
            continue;
        };
        let raw = bytes.as_slice();
        if raw.len() < 26 || !raw.starts_with(b"DQP1") || raw[10..16] != head[10..16] {
            continue;
        }
        let index = usize::from(u16::from_le_bytes([raw[16], raw[17]]));
        if index >= total {
            continue;
        }
        flags = raw[5];
        chunks[index] = Some(PackedByteArray::from(&raw[26..]));
    }
    let count = chunks.iter().flatten().count();
    if count != total {
        return fail(
            "timeout",
            &format!("Incomplete response: {count} of {total} fragments."),
            "",
        );
    }
    let mut bytes = PackedByteArray::new();
    for chunk in chunks.into_iter().flatten() {
        bytes.extend_array(&chunk);
    }
    if flags & 1 != 0 && !bytes.is_empty() {
        let n = bytes.len();
        bytes = bytes
            .to_variant()
            .call("decompress_dynamic", vslice![1i64 << 20, 3i64])
            .to();
        if bytes.is_empty() {
            return fail(
                "parse",
                "Could not decompress the payload.",
                &format!("claimed gzip, {n} bytes"),
            );
        }
    }
    let body = wire::json(&bytes.get_string_from_utf8());
    if body.try_to::<VarDictionary>().is_err() {
        return fail("parse", "Reassembled payload is not a JSON object.", "");
    }
    success(body)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserDqp {}
#[godot_api]
impl GSSimBrowserDqp {
    #[func]
    fn build_request(
        kind: i64,
        txn: i64,
        challenge: i64,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] body: crate::any_dict::Opt<
            VarDictionary,
        >,
        #[opt(default = true)] accept_gzip: bool,
    ) -> PackedByteArray {
        request(kind, txn, challenge, &body.0, accept_gzip)
    }
    #[func]
    fn parse(data: PackedByteArray) -> Option<Obj> {
        match parse(&data) {
            Ok(packet) => success(packet.to_variant()),
            Err((code, why)) => fail(code, &why, ""),
        }
    }
    #[func]
    fn reassemble(fragments: AnyArray) -> Option<Obj> {
        reassemble(fragments)
    }
    #[func]
    fn error_from_body(body: VarDictionary) -> Option<Obj> {
        error(&body)
    }
}
