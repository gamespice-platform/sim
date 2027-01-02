// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Script, Stock, build, int, now, num};
use godot::classes::Resource;
use godot::prelude::*;
thread_local! {
 static STEP:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server_security/core/gs_security_step.gd").ok();
}
static RULE: Stock = Stock::new(
    "gs_security_rule.gd",
    &["step_for", "exemption_for", "render_reason"],
);
static SESSION: Stock = Stock::new("gs_client_session.gd", &["connected_seconds"]);
static POLICY: Stock = Stock::new("gs_security_policy.gd", &["find"]);
pub(super) fn find(policy: &mut Obj, id: &StringName) -> Option<Obj> {
    if POLICY.own(policy) & 1 != 0 {
        return policy.call("find", vslice![*id]).try_to().ok();
    }
    policy
        .get("rules")
        .to::<godot::builtin::AnyArray>()
        .iter_shared()
        .filter_map(|row| row.try_to::<Obj>().ok())
        .find(|rule| rule.get("id") == id.to_variant())
}
pub(super) fn step(rule: &mut Obj, offence: i64) -> Option<Obj> {
    if RULE.own(rule) & 1 != 0 {
        return rule.call("step_for", vslice![offence]).try_to().ok();
    }
    let steps = rule.get("steps").to::<godot::builtin::AnyArray>();
    if !steps.is_empty()
        && let Ok(selected) = steps
            .at(offence.saturating_sub(1).max(0).min(steps.len() as i64 - 1) as usize)
            .try_to::<Obj>()
    {
        return Some(selected);
    }
    let mut step = STEP.with(|factory| build(factory, &[]))?;
    step.set("action", &rule.get("action"));
    step.set("duration_sec", &rule.get("duration_sec"));
    Some(step)
}
pub(super) fn exemption(rule: &mut Obj, session: Option<&Obj>) -> GString {
    if RULE.own(rule) & 2 != 0 {
        return rule
            .call("exemption_for", vslice![session.cloned()])
            .stringify();
    }
    let Some(session) = session else {
        return GString::new();
    };
    let immune = int(rule, "exempt_immunity");
    let level = int(session, "immunity");
    if immune > 0 && level >= immune {
        return GString::from(&format!("immunity {level}"));
    }
    let flags = session.get("permissions").to::<PackedStringArray>();
    for text in rule
        .get("exempt_flags")
        .to::<PackedStringArray>()
        .as_slice()
    {
        let name = GString::from(text.to_string().trim());
        if !name.is_empty() && flags.as_slice().contains(&name) {
            return GString::from(&format!("holds '{name}'"));
        }
    }
    let grace = num(rule, "grace_sec");
    if grace > 0. {
        let elapsed = if SESSION.own(session) & 1 != 0 {
            session.clone().call("connected_seconds", &[]).to::<i64>()
        } else {
            now() - int(session, "connected_at")
        };
        if (elapsed as f64) < grace {
            return GString::from(&format!("connected {elapsed}s, grace is {}s", grace as i64));
        }
    }
    GString::new()
}
pub(super) fn reason(rule: &mut Obj, count: f64, offence: i64) -> GString {
    if RULE.own(rule) & 4 != 0 {
        return rule
            .call("render_reason", vslice![count, offence])
            .stringify();
    }
    let message = rule
        .get("reason")
        .stringify()
        .to_string()
        .replace("{count}", &format!("{count:.0}"))
        .replace("{threshold}", &int(rule, "threshold").to_string())
        .replace("{window}", &format!("{:.0}", num(rule, "window_sec")))
        .replace("{event}", &rule.get("event").stringify().to_string())
        .replace("{offence}", &offence.to_string());
    GString::from(&message)
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimSecurityRule {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimSecurityRule {
    #[func(gd_self)]
    fn step_for(this: Gd<Self>, offence: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "step_for");
        step(&mut this.upcast(), offence)
    }
    #[func(gd_self)]
    fn exemption_for(this: Gd<Self>, session: Option<Obj>) -> GString {
        let _entered = crate::stock::entered(&this, "exemption_for");
        exemption(&mut this.upcast(), session.as_ref())
    }
    #[func(gd_self)]
    fn render_reason(this: Gd<Self>, count: f64, offence: i64) -> GString {
        let _entered = crate::stock::entered(&this, "render_reason");
        reason(&mut this.upcast(), count, offence)
    }
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimSecurityPolicy {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimSecurityPolicy {
    #[func(gd_self)]
    fn find(this: Gd<Self>, id: StringName) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "find");
        find(&mut this.upcast(), &id)
    }
}
