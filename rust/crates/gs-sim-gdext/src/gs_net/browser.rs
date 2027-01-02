//! Server browser fan-out. Completing a row may synchronously cancel a refresh
//! or start another one, so a finished attempt is unlinked before its signal.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::moderation::{fail, success};
use crate::{
    game_frame::obj,
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::{
    builtin::AnyArray,
    classes::{ClassDb, INode, Node, Os, Time},
    prelude::*,
};
type Obj = Gd<Object>;
mod a2s;
mod client;
mod dqp;
mod entry;
mod filter;
mod source;
mod target;
static BROWSER: Stock = Stock::new(
    "gs_browser.gd",
    &[
        "_process",
        "_check_concurrency",
        "_fill_active",
        "_begin",
        "_should_fall_back",
        "_fall_back",
        "_apply",
        "_online_count",
        "cancel",
        "start",
        "refresh_known",
    ],
);
fn now() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
fn udp() -> bool {
    !Os::singleton().has_feature("web") && ClassDb::singleton().class_exists("ENetMultiplayerPeer")
}
fn code(res: &Obj) -> GString {
    obj(res, "error").map_or_else(GString::new, |error| error.get("code").stringify())
}
fn error(code: &str, message: &str, detail: &str) -> Option<Obj> {
    fail(code, message, detail).and_then(|r| obj(&r, "error"))
}
fn check(browser: &mut Obj) -> Option<Obj> {
    if BROWSER.own(browser) & 2 != 0 {
        return browser.call("_check_concurrency", &[]).try_to().ok();
    }
    let n = whole(browser, "concurrency");
    if n < 0 {
        return fail(
            "invalid",
            &format!("concurrency {n} is negative; 0 means unlimited."),
            "",
        );
    }
    if n == 0 || n > 256 {
        let label = if n == 0 {
            "unlimited".to_string()
        } else {
            n.to_string()
        };
        if let Some(mut logger) = obj(browser, "_log_type") {
            logger.call("warn",vslice!["browser","this concurrency sends a burst of UDP that can look like a scan and lose replies",vdict!{"concurrency"=>label}]);
        }
    }
    success(Variant::nil())
}
fn online(browser: &mut Obj) -> i64 {
    if BROWSER.own(browser) & 128 != 0 {
        return browser.call("_online_count", &[]).to();
    }
    let entries = browser.get("_entries").to::<VarDictionary>();
    browser
        .get("_order")
        .to::<Array<GString>>()
        .iter_shared()
        .filter(|key| {
            entries
                .get(key)
                .and_then(|v| v.try_to::<Obj>().ok())
                .is_some_and(|entry| entry::online(&entry))
        })
        .count() as i64
}
fn done(browser: &mut Obj) {
    if !flag(browser, "_refreshing") {
        return;
    }
    browser.set("_refreshing", &false.to_variant());
    let count = online(browser);
    let refresh_finished = whole(browser, "_refresh_total");
    browser.emit_signal("refresh_finished", vslice![count, refresh_finished]);
}
fn fill(browser: &mut Obj) {
    if BROWSER.own(browser) & 4 != 0 {
        browser.call("_fill_active", &[]);
        return;
    }
    let entries = browser.get("_entries").to::<VarDictionary>();
    let pending = browser.get("_pending");
    let active = browser.get("_active").to::<AnyArray>();
    let sections = browser.get("sections").to::<PackedStringArray>();
    let cap = whole(browser, "concurrency");
    while !pending.to::<AnyArray>().is_empty() && (cap == 0 || (active.len() as i64) < cap) {
        let Ok(target) = pending.call("pop_front", &[]).try_to::<Obj>() else {
            break;
        };
        if let Some(entry) = entries
            .get(&target::key(&target))
            .and_then(|v| v.try_to::<Obj>().ok())
        {
            begin(browser, entry, sections.clone());
        }
    }
}
fn start(browser: &mut Obj) -> Option<Obj> {
    if !flag(browser, "_started") {
        browser.call("start", &[]);
    }
    if flag(browser, "_refreshing") {
        return fail("state", "A refresh is already running.", "");
    }
    let checked = check(browser)?;
    if !flag(&checked, "ok") {
        return Some(checked);
    }
    let pending = browser.get("_pending");
    pending.call("clear", &[]);
    let entries = browser.get("_entries").to::<VarDictionary>();
    for key in browser.get("_order").to::<Array<GString>>().iter_shared() {
        if let Some(target) = entries
            .get(&key)
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|e| obj(&e, "target"))
        {
            pending.call("append", vslice![target]);
        }
    }
    let count = pending.to::<AnyArray>().len() as i64;
    browser.set("_refresh_total", &count.to_variant());
    browser.emit_signal("refresh_started", vslice![count]);
    if count == 0 {
        browser.emit_signal("refresh_finished", vslice![0i64, 0i64]);
        return success(0i64.to_variant());
    }
    browser.set("_refreshing", &true.to_variant());
    fill(browser);
    success(count.to_variant())
}
pub(crate) fn refresh_known(browser: &mut Obj) -> Option<Obj> {
    if !BROWSER.extends(browser) || BROWSER.own(browser) & 1024 != 0 {
        return browser.call("refresh_known", &[]).try_to().ok();
    }
    start(browser)
}
fn issue(
    browser: &Obj,
    attempt: &mut Obj,
    target: &Obj,
    protocol: i64,
    sections: PackedStringArray,
) {
    let (factory, tried) = match protocol {
        2 => ("_a2s_type", "tried_a2s"),
        3 => ("_ws_type", "tried_web"),
        _ => ("_dqp_type", "tried_dqp"),
    };
    let Some(mut script) = obj(browser, factory) else {
        return;
    };
    let Ok(mut client) = script.call("new", vslice![*target]).try_to::<Obj>() else {
        return;
    };
    attempt.set(tried, &true.to_variant());
    let ms = whole(browser, "timeout_ms");
    client.set(
        "timeout_ms",
        &(if protocol == 3 { ms * 2 } else { ms }).to_variant(),
    );
    if protocol != 3 {
        client.set("retries", &browser.get("retries"));
    }
    if protocol == 2 {
        client.set(
            "want_players",
            &sections
                .as_slice()
                .iter()
                .any(|s| *s == "players")
                .to_variant(),
        );
    } else {
        client.set("sections", &sections.to_variant());
        let rev = if flag(browser, "conditional") {
            obj(attempt, "entry").map_or(0, |e| whole(&e, "rev"))
        } else {
            0
        };
        client.set("if_rev", &rev.to_variant());
    }
    attempt.set("client", &client.to_variant());
    client::begin(&mut client);
}
fn begin(browser: &mut Obj, entry: Obj, sections: PackedStringArray) -> Option<Obj> {
    if BROWSER.own(browser) & 8 != 0 {
        return browser
            .call("_begin", vslice![entry, sections])
            .try_to()
            .ok();
    }
    let mut attempt = obj(browser, "_attempt_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    let target = obj(&entry, "target")?;
    attempt.set("entry", &entry.to_variant());
    let has_udp = udp();
    let protocol = match whole(&target, "protocol") {
        0 if !has_udp => 3,
        0 => 1,
        p => p,
    };
    let refusal = target::refusal(Some(&target), has_udp, &target::page_host(browser));
    if let Some(reason) = refusal {
        attempt.set("skipped", &reason.to_variant());
    } else {
        issue(browser, &mut attempt, &target, protocol, sections);
    }
    browser.get("_active").call("append", vslice![attempt]);
    Some(attempt)
}
fn result(attempt: &Obj) -> Option<Obj> {
    if let Some(error) = obj(attempt, "skipped") {
        let mut res = success(Variant::nil())?;
        res.set("ok", &false.to_variant());
        res.set("error", &error.to_variant());
        return Some(res);
    }
    let Some(client) = obj(attempt, "client") else {
        return fail("internal", "No query was started.", "");
    };
    obj(&client, "result")
}
fn ping(attempt: &Obj) -> i64 {
    obj(attempt, "client").map_or(-1, |c| whole(&c, "ping_ms"))
}
fn poll(attempt: &Obj, now: i64) -> bool {
    obj(attempt, "client").is_none_or(|mut c| client::poll(&mut c, now))
}
fn retry(browser: &mut Obj, attempt: &Obj) -> bool {
    if BROWSER.own(browser) & 16 != 0 {
        return browser
            .call("_should_fall_back", vslice![*attempt])
            .booleanize();
    }
    let Some(target) = obj(attempt, "entry").and_then(|e| obj(&e, "target")) else {
        return false;
    };
    if whole(&target, "protocol") != 0 || flag(attempt, "tried_a2s") || !udp() {
        return false;
    }
    result(attempt).is_some_and(|r| {
        !flag(&r, "ok") && matches!(code(&r).to_string().as_str(), "timeout" | "parse")
    })
}
fn fallback(browser: &mut Obj, attempt: &mut Obj) {
    if BROWSER.own(browser) & 32 != 0 {
        browser.call("_fall_back", vslice![*attempt]);
        return;
    }
    if let Some(target) = obj(attempt, "entry").and_then(|e| obj(&e, "target")) {
        issue(browser, attempt, &target, 2, browser.get("sections").to());
    }
}
fn update(browser: &mut Obj, attempt: &Obj) {
    if BROWSER.own(browser) & 64 != 0 {
        browser.call("_apply", vslice![*attempt]);
        return;
    }
    let Some(mut row) = obj(attempt, "entry") else {
        return;
    };
    let res = result(attempt).or_else(|| fail("internal", "The query produced no result.", ""));
    if let Some(res) = res {
        if !flag(&res, "ok") {
            if let Some(error) = obj(&res, "error") {
                entry::offline(&mut row, error);
            }
        } else {
            row.set("ping_ms", &ping(attempt).to_variant());
            let body = res
                .get("_value")
                .try_to::<VarDictionary>()
                .unwrap_or_default();
            if flag(attempt, "tried_a2s") {
                if let Some(info) = body
                    .get("info")
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                {
                    entry::a2s(&mut row, info);
                }
                if let Some(players) = body
                    .get("players")
                    .and_then(|v| v.try_to::<AnyArray>().ok())
                {
                    entry::players(&mut row, players);
                }
            } else if let Some(applied) = entry::dqp(&mut row, body).filter(|v| !flag(v, "ok"))
                && let Some(error) = obj(&applied, "error")
            {
                entry::offline(&mut row, error);
            }
        }
    }
    browser.emit_signal("entry_updated", vslice![row]);
    if flag(attempt, "direct") {
        let mut attempt = attempt.clone();
        attempt.set("complete", &true.to_variant());
        attempt.emit_signal("completed", &[]);
    }
}
fn process(browser: &mut Obj) {
    let active = browser.get("_active").to::<AnyArray>();
    if active.is_empty() {
        return;
    }
    let now = now();
    for i in (0..active.len()).rev() {
        let Some(mut attempt) = active.get(i).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if !poll(&attempt, now) {
            continue;
        }
        if retry(browser, &attempt) {
            fallback(browser, &mut attempt);
            continue;
        }
        browser.get("_active").call("remove_at", vslice![i as i64]);
        update(browser, &attempt);
    }
    if !flag(browser, "_refreshing") {
        return;
    }
    fill(browser);
    if active.is_empty() && browser.get("_pending").to::<AnyArray>().is_empty() {
        done(browser);
    }
}
fn cancel(browser: &mut Obj) {
    let active = browser.get("_active").to::<AnyArray>();
    let active = crate::any_dict::array(active);
    browser.get("_active").call("clear", &[]);
    browser.get("_pending").call("clear", &[]);
    for row in active.iter_shared() {
        let Ok(mut attempt) = row.try_to::<Obj>() else {
            continue;
        };
        if let Some(mut client) = obj(&attempt, "client") {
            client::close(&mut client);
        }
        if flag(&attempt, "direct") {
            attempt.set("complete", &true.to_variant());
            attempt.emit_signal("completed", &[]);
        }
    }
    done(browser);
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimBrowser {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimBrowser {
    fn process(&mut self, _delta: f64) {
        process(&mut self.to_gd().upcast())
    }
}
#[godot_api]
impl GSSimBrowser {
    #[func(gd_self)]
    fn filtered(this: Gd<Self>) -> AnyArray {
        filter::filtered(&this.upcast())
    }
    #[func(gd_self)]
    fn _start_refresh(this: Gd<Self>) -> Option<Obj> {
        start(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _check_concurrency(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_check_concurrency");
        check(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _fill_active(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_fill_active");
        fill(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _begin(this: Gd<Self>, entry: Obj, want: PackedStringArray) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_begin");
        begin(&mut this.upcast(), entry, want)
    }
    #[func(gd_self)]
    fn _should_fall_back(this: Gd<Self>, attempt: Obj) -> bool {
        let _entered = crate::stock::entered(&this, "_should_fall_back");
        retry(&mut this.upcast(), &attempt)
    }
    #[func(gd_self)]
    fn _fall_back(this: Gd<Self>, mut attempt: Obj) {
        let _entered = crate::stock::entered(&this, "_fall_back");
        fallback(&mut this.upcast(), &mut attempt)
    }
    #[func(gd_self)]
    fn _apply(this: Gd<Self>, attempt: Obj) {
        let _entered = crate::stock::entered(&this, "_apply");
        update(&mut this.upcast(), &attempt)
    }
    #[func(gd_self)]
    fn _online_count(this: Gd<Self>) -> i64 {
        let _entered = crate::stock::entered(&this, "_online_count");
        online(&mut this.upcast())
    }
    #[func(gd_self)]
    fn cancel(this: Gd<Self>) {
        cancel(&mut this.upcast())
    }
    #[func]
    fn probe_refusal(target: Option<Obj>, has_udp: bool, page_host: GString) -> Option<Obj> {
        target::refusal(target.as_ref(), has_udp, &page_host)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserAttempt {}
#[godot_api]
impl GSSimBrowserAttempt {
    #[func(gd_self)]
    fn poll(this: Gd<Self>, now_ms: i64) -> bool {
        poll(&this.upcast(), now_ms)
    }
    #[func(gd_self)]
    fn result(this: Gd<Self>) -> Option<Obj> {
        result(&this.upcast())
    }
    #[func(gd_self)]
    fn ping_ms(this: Gd<Self>) -> i64 {
        ping(&this.upcast())
    }
}
