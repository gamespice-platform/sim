// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    Obj, Script, Stock, build, increment, int, now, num, obj, rule, subject, table, window,
};
use godot::classes::{Node, RefCounted};
use godot::prelude::*;
static MANAGER: Stock = Stock::new(
    "gs_security_manager.gd",
    &[
        "report",
        "_evaluate",
        "_act",
        "_notify",
        "_sweep_offences",
        "is_enabled",
        "is_dry_run",
        "moderation_store",
    ],
);
static LEDGER: Stock = Stock::new("gs_security_ledger.gd", &["record"]);
thread_local! {
 static WINDOW:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server_security/core/gs_security_window.gd").ok();
 static EVENT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server_security/core/gs_security_event.gd").ok();
}
fn store(manager: &mut Obj) -> Option<Obj> {
    if let Some(existing) = obj(manager, "moderation") {
        return Some(existing);
    }
    let hub = crate::gs_net::content::platform::service("gs_moderation")?;
    manager.set("moderation", &hub.to_variant());
    Some(hub)
}
fn setting(manager: &Obj, dry: bool) -> bool {
    let Some(config) = obj(manager, "config") else {
        return dry;
    };
    if !dry && (!manager.get("_attached").booleanize() || !config.get("enabled").booleanize()) {
        return false;
    }
    let default = dry && config.get("dry_run").booleanize();
    let Some(mut console) = obj(manager, "server").and_then(|server| obj(&server, "console"))
    else {
        return !dry || default;
    };
    let name = if dry {
        "sv_security_dryrun"
    } else {
        "sv_security"
    };
    console
        .call("get_bool", vslice![name, !dry || default])
        .booleanize()
}
fn enabled(manager: &mut Obj) -> bool {
    if MANAGER.own(manager) & 32 != 0 {
        return manager.call("is_enabled", &[]).booleanize();
    }
    setting(manager, false)
}
fn rules(manager: &Obj, event: &StringName) -> VarArray {
    table(manager, "_by_event")
        .get(event)
        .map(|r| r.to::<VarArray>())
        .unwrap_or_default()
}
fn make(name: &StringName, subject: &GString, weight: f64, detail: &VarDictionary) -> Option<Obj> {
    let mut event = EVENT.with(|f| build(f, &[]))?;
    event.set("name", &name.to_variant());
    event.set("subject", &subject.to_variant());
    event.set("weight", &weight.to_variant());
    event.set("detail", &detail.to_variant());
    Some(event)
}
fn sweep(manager: &mut Obj, time: i64) {
    if time - int(manager, "_last_offence_sweep") < 300 {
        return;
    }
    manager.set("_last_offence_sweep", &time.to_variant());
    let Some(mut policy) = obj(manager, "policy") else {
        return;
    };
    let mut entries = table(manager, "_offences");
    for key in entries.keys_array().iter_shared() {
        let state = entries.at(&key).to::<VarArray>();
        let tag = key.stringify().to_string();
        let id = StringName::from(tag.split('|').next().unwrap_or_default());
        let memory =
            rule::find(&mut policy, &id).map_or(86400., |rule| num(&rule, "offence_memory_sec"));
        if memory > 0. && (time - state.at(1).to::<i64>()) as f64 > memory {
            entries.remove(&key);
        }
    }
}
fn evaluate(manager: &mut Obj, rule: Obj, event: Obj) {
    let subject = event.get("subject").stringify();
    if subject.is_empty() {
        return;
    }
    let key = rule.get("id");
    let mut windows = table(manager, "_windows");
    let mut window = if let Some(window) = windows
        .get(&key)
        .and_then(|value| value.try_to::<Obj>().ok())
    {
        window
    } else {
        let Some(window) = WINDOW.with(|factory| build(factory, vslice![rule.get("window_sec")]))
        else {
            return;
        };
        windows.set(&key, &window);
        window
    };
    let threshold = int(&rule, "threshold");
    let count = window::add(&mut window, &subject, num(&event, "weight"), threshold);
    if count < (threshold as f64) {
        return;
    }
    let id = GString::from(&format!("{}|{subject}", key.stringify()));
    let time = now();
    let mut offences = table(manager, "_offences");
    let state = offences
        .get(&id)
        .map(|row| row.to::<VarArray>())
        .unwrap_or_else(|| varray![0i64, 0i64]);
    let last = state.at(1).to::<i64>();
    let elapsed = (time - last) as f64;
    if last > 0 && elapsed < num(&rule, "cooldown_sec") {
        return;
    }
    let memory = num(&rule, "offence_memory_sec");
    let offence = if last > 0 && memory > 0. && elapsed > memory {
        1
    } else {
        state.at(0).to::<i64>() + 1
    };
    offences.set(&id, &varray![offence, time]);
    let hooks = MANAGER.own(manager);
    if hooks & 16 != 0 {
        manager.call("_sweep_offences", vslice![time]);
    } else {
        sweep(manager, time)
    }
    if hooks & 4 != 0 {
        manager.call("_act", vslice![rule, event, count, offence]);
    } else {
        act(manager, rule, event, count, offence)
    }
}
fn evaluate_one(manager: &mut Obj, rule: Obj, event: Obj) {
    if MANAGER.own(manager) & 2 != 0 {
        manager.call("_evaluate", vslice![rule, event]);
    } else {
        evaluate(manager, rule, event)
    }
}
fn report(manager: &mut Obj, event: Obj) {
    if !enabled(manager) {
        return;
    }
    let rows = rules(manager, &event.get("name").to());
    if rows.is_empty() {
        return;
    }
    increment(manager, "_events_seen");
    for rule in rows
        .iter_shared()
        .filter_map(|rule| rule.try_to::<Obj>().ok())
    {
        evaluate_one(manager, rule, event.clone())
    }
}
pub(super) fn report_address(
    manager: &mut Obj,
    name: &str,
    address: GString,
    detail: VarDictionary,
) {
    let Some(mut event) = make(
        &StringName::from(name),
        &subject::address(&address),
        1.,
        &detail,
    ) else {
        return;
    };
    event.set("address", &address.to_variant());
    if MANAGER.own(manager) & 1 != 0 {
        manager.call("report", vslice![event]);
    } else {
        report(manager, event)
    }
}
fn record(ledger: &mut Obj, entry: &Obj) {
    if LEDGER.own(ledger) & 1 != 0 {
        ledger.call("record", vslice![*entry]);
        return;
    }
    let rows = ledger.get("_entries");
    rows.call("append", vslice![*entry]);
    increment(ledger, "_total");
    if entry.get("applied").booleanize() {
        increment(ledger, "_applied")
    }
    let limit = int(ledger, "limit");
    let n = rows.call("size", &[]).to::<i64>();
    if n > limit {
        ledger.set("_entries", &rows.call("slice", vslice![n - limit]));
    }
}
fn act(manager: &mut Obj, mut rule: Obj, event: Obj, count: f64, offence: i64) {
    let Some(step) = rule::step(&mut rule, offence) else {
        return;
    };
    let reason = rule::reason(&mut rule, count, offence);
    let Some(mut entry) =
        obj(manager, "_entry_type").and_then(|mut cls| cls.call("new", &[]).try_to::<Obj>().ok())
    else {
        return;
    };
    let session = obj(&event, "session");
    let action = int(&step, "action");
    let duration = int(&step, "duration_sec");
    let subject = event.get("subject").stringify();
    let id = rule.get("id");
    entry.set("at", &now().to_variant());
    entry.set("rule_id", &id);
    entry.set("event", &event.get("name"));
    entry.set("subject", &subject.to_variant());
    entry.set("count", &count.to_variant());
    entry.set("threshold", &rule.get("threshold"));
    entry.set("window_sec", &rule.get("window_sec"));
    entry.set("offence", &offence.to_variant());
    entry.set("action", &action.to_variant());
    entry.set("duration_sec", &duration.to_variant());
    if let Some(session) = &session {
        entry.set("detail", &session.get("display_name"))
    }
    let mut withheld = rule::exemption(&mut rule, session.as_ref());
    let hooks = MANAGER.own(manager);
    if withheld.is_empty() {
        let dry = if hooks & 64 != 0 {
            manager.call("is_dry_run", &[]).booleanize()
        } else {
            setting(manager, true)
        };
        if !subject::allowed(&subject) {
            withheld = GString::from("protected subject")
        } else if dry {
            withheld = GString::from("dry run")
        } else if action == 0 {
            withheld = GString::from("rule counts only")
        } else {
            let hub = if hooks & 128 != 0 {
                manager.call("moderation_store", &[]).try_to::<Obj>().ok()
            } else {
                store(manager)
            };
            let issuer = GString::from(&format!("security:{}", id.stringify()));
            let Some(result) = super::actions::apply(
                action,
                &subject,
                duration,
                &reason,
                &issuer,
                hub,
                obj(manager, "server"),
                session.clone(),
            ) else {
                return;
            };
            if result.get("ok").booleanize() {
                entry.set("applied", &true.to_variant());
                manager.emit_signal("acted", vslice![subject, action, duration, id]);
            } else if let Some(error) = obj(&result, "error") {
                withheld = error.get("message").stringify()
            }
        }
    }
    entry.set("withheld", &withheld.to_variant());
    if let Some(mut window) = table(manager, "_windows")
        .get(&id)
        .and_then(|v| v.try_to::<Obj>().ok())
    {
        window::clear(&mut window, &subject)
    }
    if let Some(mut ledger) = obj(manager, "ledger") {
        record(&mut ledger, &entry)
    }
    manager.emit_signal("tripped", vslice![entry]);
    manager.call("_log", vslice![rule, entry]);
    if hooks & 8 != 0 {
        manager.call("_notify", vslice![rule, step, entry, event, reason]);
    } else {
        notify(manager, &step, &entry, &event, &reason)
    }
}
fn notify(manager: &Obj, step: &Obj, entry: &Obj, event: &Obj, reason: &GString) {
    let Some(mut server) = obj(manager, "server") else {
        return;
    };
    let (Some(mut chat), Some(config)) = (obj(&server, "chat"), obj(manager, "config")) else {
        return;
    };
    let applied = entry.get("applied").booleanize();
    let session = obj(event, "session");
    let action = int(step, "action");
    if config.get("notify_subject").booleanize()
        && applied
        && !matches!(action, 5 | 6)
        && let Some(session) = &session
    {
        let text = step.get("message").stringify();
        chat.call(
            "send_system_to",
            vslice![
                *session,
                if text.is_empty() {
                    reason.clone()
                } else {
                    text
                }
            ],
        );
    }
    if !config.get("notify_admins").booleanize() {
        return;
    }
    let what = super::actions::description(action, int(step, "duration_sec"));
    let note = GString::from(&format!(
        "[guard] {}: {}{what}",
        subject::describe(&entry.get("subject").stringify()),
        if applied { "" } else { "would " }
    ));
    let flag = config.get("notify_flag").stringify();
    for row in server
        .call("sessions", &[])
        .to::<godot::builtin::AnyArray>()
        .iter_shared()
    {
        let Ok(other) = row.try_to::<Obj>() else {
            continue;
        };
        if session.as_ref() == Some(&other)
            || (!flag.is_empty()
                && !other
                    .get("permissions")
                    .to::<PackedStringArray>()
                    .as_slice()
                    .contains(&flag))
        {
            continue;
        }
        chat.call("send_system_to", vslice![other, note]);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimSecurityLedger {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimSecurityLedger {
    #[func(gd_self)]
    fn record(this: Gd<Self>, entry: Obj) {
        let _entered = crate::stock::entered(&this, "record");
        record(&mut this.upcast(), &entry)
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimSecurityManager {
    base: Base<Node>,
}
#[godot_api]
impl GSSimSecurityManager {
    #[func(gd_self)]
    fn moderation_store(this: Gd<Self>) -> Option<Obj> {
        store(&mut this.upcast())
    }
    #[func(gd_self)]
    fn is_enabled(this: Gd<Self>) -> bool {
        setting(&this.upcast(), false)
    }
    #[func(gd_self)]
    fn is_dry_run(this: Gd<Self>) -> bool {
        setting(&this.upcast(), true)
    }
    #[func(gd_self)]
    fn report(this: Gd<Self>, event: Option<Obj>) {
        if let Some(event) = event {
            report(&mut this.upcast(), event)
        }
    }
    #[func(gd_self)]
    fn report_session(
        this: Gd<Self>,
        event_name: StringName,
        session: Option<Obj>,
        #[opt(default = 1.0)] weight: f64,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] detail: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) {
        let mut manager = this.upcast::<Object>();
        let Some(session) = session else { return };
        if !enabled(&mut manager) {
            return;
        }
        for rule in rules(&manager, &event_name)
            .iter_shared()
            .filter_map(|r| r.try_to::<Obj>().ok())
        {
            for subject in subject::all(&session, int(&rule, "scope")).as_slice() {
                let Some(mut event) = make(&event_name, subject, weight, &detail.0) else {
                    return;
                };
                event.set("session", &session.to_variant());
                event.set("uid", &subject::uid(&session).to_variant());
                event.set("address", &session.get("address"));
                evaluate_one(&mut manager, rule.clone(), event);
            }
        }
    }
    #[func(gd_self)]
    fn report_address(
        this: Gd<Self>,
        event_name: StringName,
        address: GString,
        #[opt(default = 1.0)] weight: f64,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] detail: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) {
        let mut manager = this.upcast::<Object>();
        let Some(mut event) = make(&event_name, &subject::address(&address), weight, &detail.0)
        else {
            return;
        };
        event.set("address", &address.to_variant());
        if MANAGER.own(&manager) & 1 != 0 {
            manager.call("report", vslice![event]);
        } else {
            report(&mut manager, event)
        }
    }
    #[func(gd_self)]
    fn _evaluate(this: Gd<Self>, rule: Obj, event: Obj) {
        evaluate(&mut this.upcast(), rule, event)
    }
    #[func(gd_self)]
    fn _act(this: Gd<Self>, rule: Obj, event: Obj, count: f64, offence: i64) {
        act(&mut this.upcast(), rule, event, count, offence)
    }
    #[func(gd_self)]
    fn _notify(this: Gd<Self>, _rule: Obj, step: Obj, entry: Obj, event: Obj, reason: GString) {
        notify(&this.upcast(), &step, &entry, &event, &reason)
    }
    #[func(gd_self)]
    fn _sweep_offences(this: Gd<Self>, now: i64) {
        sweep(&mut this.upcast(), now)
    }
}
