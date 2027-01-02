// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Script, Stock, build, int, now, subject};
use godot::classes::{RefCounted, Resource};
use godot::prelude::*;
thread_local! {
 static RESULT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_result.gd").ok();
 static ERROR:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_error.gd").ok();
}
static SESSION: Stock = Stock::new("gs_client_session.gd", &["silence"]);
fn result(value: &str, code: Option<&str>, detail: &str) -> Option<Obj> {
    let mut result = RESULT.with(|script| build(script, &[]))?;
    if let Some(code) = code {
        let mut error = ERROR.with(|script| build(script, &[]))?;
        error.set("code", &code.to_variant());
        error.set("message", &value.to_variant());
        error.set("detail", &detail.to_variant());
        result.set("error", &error.to_variant());
    } else {
        result.set("ok", &true.to_variant());
        result.set("_value", &value.to_variant());
    }
    Some(result)
}
fn success(value: &str) -> Option<Obj> {
    result(value, None, "")
}
fn fail(code: &str, message: &str) -> Option<Obj> {
    result(message, Some(code), "")
}
fn name(kind: i64) -> String {
    match kind {
        0 => "none",
        1 => "warn",
        2 => "gag",
        3 => "voice_mute",
        4 => "silence",
        5 => "kick",
        6 => "ban",
        _ => return format!("unknown({kind})"),
    }
    .to_owned()
}
fn timed(kind: i64) -> bool {
    matches!(kind, 2 | 3 | 4 | 6)
}
fn duration(seconds: i64) -> String {
    match seconds {
        ..=0 => "permanent".to_owned(),
        1..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86399 => format!("{:.1}h", seconds as f64 / 3600.),
        _ => format!("{:.1}d", seconds as f64 / 86400.),
    }
}
pub(super) fn description(action: i64, seconds: i64) -> String {
    if timed(action) && seconds > 0 {
        format!("{} {}", name(action), duration(seconds))
    } else {
        name(action)
    }
}
fn mod_kind(kind: i64) -> i64 {
    match kind {
        1 => 4,
        2 | 4 => 3,
        3 => 2,
        5 => 1,
        6 => 0,
        _ => -1,
    }
}
fn issue(
    manager: &mut Obj,
    kind: i64,
    subject: &GString,
    seconds: i64,
    reason: &GString,
    issuer: &GString,
) -> Option<Obj> {
    let answer = manager.call(
        "issue",
        vslice![kind, *subject, *reason, *issuer, seconds, 0x7fff_ffffi64],
    );
    if let Ok(result) = answer.try_to::<Obj>()
        && result
            .get_script()
            .is_some_and(|s| s.get_global_name() == "GSResult")
    {
        return Some(result);
    }
    fail(
        "invalid",
        "The moderation store answered with something else.",
    )
}
fn durable(
    kind: i64,
    subject: &GString,
    seconds: i64,
    reason: &GString,
    issuer: &GString,
    manager: Option<Obj>,
) -> Option<Obj> {
    let Some(mut manager) = manager else {
        return fail("unsupported", "No moderation store is installed.");
    };
    if !manager.has_method("issue") {
        return result(
            "What is registered as the moderation store cannot issue punishments.",
            Some("invalid"),
            &format!("got a {}", manager.get_class()),
        );
    }
    let action = mod_kind(kind);
    if action < 0 {
        return fail(
            "unsupported",
            &format!("{} has no durable form.", name(kind)),
        );
    }
    let answer = issue(
        &mut manager,
        action,
        subject,
        if timed(kind) { seconds } else { 0 },
        reason,
        issuer,
    )?;
    if kind == 4 {
        let voice = issue(&mut manager, 2, subject, seconds, reason, issuer)?;
        if !answer.get("ok").booleanize() {
            return Some(voice);
        }
    }
    Some(answer)
}
fn immediate(
    kind: i64,
    seconds: i64,
    reason: &GString,
    server: Option<Obj>,
    session: Option<Obj>,
) -> Option<Obj> {
    let Some(mut session) = session else {
        return fail("state", "No live session.");
    };
    if kind == 1 {
        return success("warned");
    }
    if matches!(kind, 5 | 6) {
        let Some(mut server) = server else {
            return fail("state", "No server to kick from.");
        };
        return server.call("kick", vslice![session, *reason]).try_to().ok();
    }
    if !matches!(kind, 2..=4) {
        return fail("invalid", "Unknown action.");
    }
    let muted = kind != 2 || session.get("muted").booleanize();
    let gagged = kind != 3 || session.get("gagged").booleanize();
    if SESSION.own(&session) & 1 != 0 {
        session.call("silence", vslice![muted, gagged, seconds]);
    } else {
        session.set("muted", &muted.to_variant());
        session.set("gagged", &gagged.to_variant());
        session.set(
            "mute_expires_at",
            &(if seconds > 0 { now() + seconds } else { 0 }).to_variant(),
        );
    }
    success(match kind {
        2 => "gagged",
        3 => "voice muted",
        _ => "silenced",
    })
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(super) fn apply(
    kind: i64,
    subject: &GString,
    seconds: i64,
    reason: &GString,
    issuer: &GString,
    manager: Option<Obj>,
    server: Option<Obj>,
    session: Option<Obj>,
) -> Option<Obj> {
    if kind == 0 {
        return success("counted");
    }
    if !subject::allowed(subject) {
        return success("exempt subject");
    }
    let mut record = durable(kind, subject, seconds, reason, issuer, manager)?;
    let live = immediate(kind, seconds, reason, server, session)?;
    if record.get("ok").booleanize() {
        return success(&format!(
            "{} (recorded{})",
            name(kind),
            if live.get("ok").booleanize() {
                ""
            } else {
                ", session miss"
            }
        ));
    }
    if live.get("ok").booleanize() {
        return success(&format!("{} (session only)", name(kind)));
    }
    record
        .call(
            "wrap",
            vslice![GString::from(&format!(
                "could not apply {} to {subject}",
                name(kind)
            ))],
        )
        .try_to()
        .ok()
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimSecurityAction {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimSecurityAction {
    #[func]
    fn kind_name(kind: i64) -> GString {
        GString::from(&name(kind))
    }
    #[func]
    fn is_removal(kind: i64) -> bool {
        matches!(kind, 5 | 6)
    }
    #[func]
    fn takes_duration(kind: i64) -> bool {
        timed(kind)
    }
    #[func]
    fn format_duration(seconds: i64) -> GString {
        GString::from(&duration(seconds))
    }
    #[func]
    fn _to_mod_kind(kind: i64) -> i64 {
        mod_kind(kind)
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn apply(
        kind: i64,
        subject: GString,
        duration_sec: i64,
        reason: GString,
        issuer: GString,
        moderation: Option<Obj>,
        server: Option<Obj>,
        session: Option<Obj>,
    ) -> Option<Obj> {
        apply(
            kind,
            &subject,
            duration_sec,
            &reason,
            &issuer,
            moderation,
            server,
            session,
        )
    }
    #[func]
    fn _apply_durable(
        kind: i64,
        subject: GString,
        duration_sec: i64,
        reason: GString,
        issuer: GString,
        moderation: Option<Obj>,
    ) -> Option<Obj> {
        durable(kind, &subject, duration_sec, &reason, &issuer, moderation)
    }
    #[func]
    fn _issue(
        mut moderation: Obj,
        mod_kind: i64,
        subject: GString,
        duration_sec: i64,
        reason: GString,
        issuer: GString,
    ) -> Option<Obj> {
        issue(
            &mut moderation,
            mod_kind,
            &subject,
            duration_sec,
            &reason,
            &issuer,
        )
    }
    #[func]
    fn _apply_to_session(
        kind: i64,
        duration_sec: i64,
        reason: GString,
        server: Option<Obj>,
        session: Option<Obj>,
    ) -> Option<Obj> {
        immediate(kind, duration_sec, &reason, server, session)
    }
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimSecurityStep {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimSecurityStep {
    #[func(gd_self)]
    fn describe(this: Gd<Self>) -> GString {
        let step = this.upcast::<Object>();
        GString::from(&description(
            int(&step, "action"),
            int(&step, "duration_sec"),
        ))
    }
}
