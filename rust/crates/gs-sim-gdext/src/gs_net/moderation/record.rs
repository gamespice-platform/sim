// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Script, Stock, fail, field, new, now, success, table};
use godot::classes::Resource;
use godot::prelude::*;
static RECORD: Stock = Stock::new(
    "gs_punishment.gd",
    &[
        "is_active",
        "applies_to",
        "to_dictionary",
        "validate",
        "player_message",
    ],
);
thread_local! {
 static PUNISHMENT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_moderation/core/gs_punishment.gd").ok();
}
pub(super) fn fresh() -> Option<Obj> {
    PUNISHMENT.with(new)
}
pub(super) fn active(record: &Obj, at: i64) -> bool {
    if RECORD.own(record) & 1 != 0 {
        return record.clone().call("is_active", vslice![at]).booleanize();
    }
    let expiry = field(record, "expires_at");
    !record.get("revoked").booleanize()
        && !matches!(field(record, "kind"), 1 | 4)
        && (expiry == 0 || at < expiry)
}
pub(super) fn applies(record: &Obj, scope: &GString) -> bool {
    if RECORD.own(record) & 2 != 0 {
        return record
            .clone()
            .call("applies_to", vslice![*scope])
            .booleanize();
    }
    let own = record.get("scope").stringify();
    own.is_empty() || scope.is_empty() || own == *scope
}
pub(super) fn token(kind: i64) -> &'static str {
    match kind {
        0 => "ban",
        1 => "kick",
        2 => "voice_mute",
        3 => "gag",
        _ => "warn",
    }
}
pub(super) fn name(kind: i64) -> &'static str {
    match kind {
        0 => "banned",
        1 => "kicked",
        2 => "voice muted",
        3 => "gagged",
        4 => "warned",
        _ => "punished",
    }
}
fn kind(s: &GString) -> i64 {
    match s.to_string().trim().to_lowercase().as_str() {
        "ban" | "banned" => 0,
        "kick" | "kicked" => 1,
        "mute" | "voice_mute" | "voice" => 2,
        "gag" | "gagged" | "chat" => 3,
        _ => 4,
    }
}
pub(super) fn duration(sec: i64) -> String {
    match sec {
        ..=0 => "0s".to_owned(),
        1..=59 => format!("{sec}s"),
        60..=3599 => format!("{}m", sec / 60),
        3600..=86399 => format!("{}h {}m", sec / 3600, sec % 3600 / 60),
        _ => format!("{}d {}h", sec / 86400, sec % 86400 / 3600),
    }
}
pub(super) fn message(record: &Obj) -> GString {
    if RECORD.own(record) & 16 != 0 {
        return record.clone().call("player_message", &[]).stringify();
    }
    let until = field(record, "expires_at");
    let left = if until > 0 { until - now() } else { 0 };
    let period = if left > 0 {
        format!(" for {}", duration(left))
    } else {
        String::new()
    };
    let reason = record.get("reason").stringify();
    let reason = if reason.is_empty() {
        "no reason given".to_owned()
    } else {
        reason.to_string()
    };
    GString::from(&format!(
        "You are {}{period}: {reason}",
        name(field(record, "kind"))
    ))
}
pub(super) fn validate(record: &Obj) -> Option<Obj> {
    if RECORD.own(record) & 8 != 0 {
        return record.clone().call("validate", &[]).try_to().ok();
    }
    if record
        .get("subject")
        .stringify()
        .to_string()
        .trim()
        .is_empty()
    {
        return fail("invalid", "A punishment needs somebody to be against.", "");
    }
    if record.get("id").stringify().to_string().trim().is_empty() {
        return fail("invalid", "A punishment needs an id.", "");
    }
    let issued = field(record, "issued_at");
    let expiry = field(record, "expires_at");
    if expiry != 0 && expiry <= issued {
        return fail(
            "invalid",
            "A punishment that expires before it was issued enforces nothing.",
            &format!("issued {issued}, expires {expiry}"),
        );
    }
    success(true.to_variant())
}
pub(super) fn encode(record: &Obj) -> VarDictionary {
    if RECORD.own(record) & 4 != 0 {
        return record.clone().call("to_dictionary", &[]).to();
    }
    let mut out = VarDictionary::new();
    for key in [
        "id",
        "subject",
        "reason",
        "issuer",
        "issued_at",
        "expires_at",
    ] {
        out.set(key, &record.get(key))
    }
    out.set("kind", token(field(record, "kind")));
    for key in ["scope", "issuer_immunity"] {
        let value = record.get(key);
        if value.booleanize() {
            out.set(key, &value)
        }
    }
    if record.get("revoked").booleanize() {
        for key in ["revoked", "revoked_by", "revoked_at"] {
            out.set(key, &record.get(key))
        }
        let reason = record.get("revoke_reason");
        if reason.booleanize() {
            out.set("revoke_reason", &reason)
        }
    }
    let evidence = table(record, "evidence");
    if !evidence.is_empty() {
        out.set("evidence", &evidence.duplicate_deep())
    }
    out
}
pub(super) fn decode(data: &VarDictionary) -> Option<Obj> {
    let mut record = fresh()?;
    for key in [
        "id",
        "subject",
        "reason",
        "issuer",
        "scope",
        "revoked_by",
        "revoke_reason",
    ] {
        if let Some(raw) = data.get(key) {
            record.set(key, &raw.stringify().to_variant())
        }
    }
    for key in ["issued_at", "expires_at", "issuer_immunity", "revoked_at"] {
        if let Some(raw) = data.get(key) {
            let value = raw
                .try_to::<i64>()
                .or_else(|_| raw.try_to::<f64>().map(|f| f as i64))
                .unwrap_or_else(|_| raw.stringify().to_int());
            record.set(key, &value.to_variant());
        }
    }
    if let Some(value) = data.get("kind") {
        record.set("kind", &kind(&value.stringify()).to_variant())
    }
    if let Some(flag) = data.get("revoked") {
        record.set("revoked", &flag.booleanize().to_variant())
    }
    if let Some(evidence) = data
        .get("evidence")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        record.set("evidence", &evidence.duplicate_deep().to_variant())
    }
    Some(record)
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimPunishment {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimPunishment {
    #[func(gd_self)]
    fn is_active(this: Gd<Self>, #[opt(default = 0)] now_: i64) -> bool {
        let _entered = crate::stock::entered(&this, "is_active");
        active(&this.upcast(), if now_ > 0 { now_ } else { now() })
    }
    #[func(gd_self)]
    fn applies_to(this: Gd<Self>, server_scope: GString) -> bool {
        let _entered = crate::stock::entered(&this, "applies_to");
        applies(&this.upcast(), &server_scope)
    }
    #[func(gd_self)]
    fn remaining(this: Gd<Self>, #[opt(default = 0)] now_: i64) -> i64 {
        let expiry = field(&this.upcast(), "expires_at");
        if expiry == 0 {
            return -1;
        }
        (expiry - if now_ > 0 { now_ } else { now() }).max(0)
    }
    #[func(gd_self)]
    fn is_permanent(this: Gd<Self>) -> bool {
        field(&this.upcast(), "expires_at") == 0
    }
    #[func(gd_self)]
    fn player_message(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "player_message");
        message(&this.upcast())
    }
    #[func]
    fn kind_name(k: i64) -> GString {
        GString::from(name(k))
    }
    #[func]
    fn kind_token(k: i64) -> GString {
        GString::from(token(k))
    }
    #[func]
    fn kind_from_name(name: GString) -> i64 {
        kind(&name)
    }
    #[func]
    fn format_duration(seconds: i64) -> GString {
        GString::from(&duration(seconds))
    }
    #[func(gd_self)]
    fn validate(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "validate");
        validate(&this.upcast())
    }
    #[func(gd_self)]
    fn to_dictionary(this: Gd<Self>) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "to_dictionary");
        encode(&this.upcast())
    }
    #[func]
    fn decode(data: VarDictionary) -> Option<Obj> {
        decode(&data)
    }
}
