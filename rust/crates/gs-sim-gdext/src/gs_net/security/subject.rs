// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, obj};
use godot::classes::RefCounted;
use godot::prelude::*;
static SESSION: Stock = Stock::new("gs_client_session.gd", &["uid"]);
pub(super) fn uid(session: &Obj) -> GString {
    if SESSION.own(session) & 1 != 0 {
        return session.clone().call("uid", &[]).stringify();
    }
    obj(session, "identity")
        .map(|identity| identity.get("uid"))
        .filter(|v| !v.is_nil())
        .map_or_else(GString::new, |v| v.stringify())
}
pub(super) fn normalise(address: &GString) -> GString {
    let raw = address.to_string().trim().to_lowercase();
    GString::from(raw.strip_prefix("::ffff:").unwrap_or(&raw))
}
pub(super) fn address(raw: &GString) -> GString {
    GString::from(&format!("ip:{}", normalise(raw)))
}
fn account(raw: &GString) -> GString {
    GString::from(&format!("uid:{}", raw.to_string().trim()))
}
fn value(raw: &str) -> &str {
    raw.strip_prefix("uid:")
        .or_else(|| raw.strip_prefix("ip:"))
        .unwrap_or(raw)
}
pub(super) fn allowed(subject: &GString) -> bool {
    let raw = subject.to_string();
    if let Some(ip) = raw.strip_prefix("ip:") {
        return !matches!(ip, "127.0.0.1" | "::1" | "localhost" | "unknown" | "");
    }
    !value(&raw).trim().is_empty()
}
pub(super) fn describe(subject: &GString) -> GString {
    let raw = subject.to_string();
    if let Some(uid) = raw.strip_prefix("uid:") {
        GString::from(&format!("account {uid}"))
    } else if let Some(ip) = raw.strip_prefix("ip:") {
        GString::from(&format!("address {ip}"))
    } else {
        subject.clone()
    }
}
pub(super) fn all(session: &Obj, scope: i64) -> PackedStringArray {
    let mut out = PackedStringArray::new();
    if matches!(scope, 0 | 2) {
        let user = uid(session);
        if !user.is_empty() {
            out.push(&account(&user))
        }
    }
    if scope == 2 || out.is_empty() {
        out.push(&address(&session.get("address").stringify()))
    }
    out
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimSecuritySubject {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimSecuritySubject {
    #[func]
    fn for_uid(uid: GString) -> GString {
        account(&uid)
    }
    #[func]
    fn for_address(address_: GString) -> GString {
        address(&address_)
    }
    #[func]
    fn is_uid(subject: GString) -> bool {
        subject.to_string().starts_with("uid:")
    }
    #[func]
    fn is_address(subject: GString) -> bool {
        subject.to_string().starts_with("ip:")
    }
    #[func]
    fn value_of(subject: GString) -> GString {
        GString::from(value(&subject.to_string()))
    }
    #[func]
    fn normalise_address(address: GString) -> GString {
        normalise(&address)
    }
    #[func]
    fn may_act_on(subject: GString) -> bool {
        allowed(&subject)
    }
    #[func]
    fn describe(subject: GString) -> GString {
        describe(&subject)
    }
    #[func]
    fn of_session(session: Option<Obj>, scope: i64) -> GString {
        let Some(session) = session else {
            return GString::new();
        };
        let uid = uid(&session);
        if scope == 1 || uid.is_empty() {
            address(&session.get("address").stringify())
        } else {
            account(&uid)
        }
    }
    #[func]
    fn all_of_session(session: Option<Obj>, scope: i64) -> PackedStringArray {
        session.map_or_else(PackedStringArray::new, |session| all(&session, scope))
    }
}
