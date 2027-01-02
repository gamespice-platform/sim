// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, increment, int, num, table, ticks};
use godot::classes::RefCounted;
use godot::prelude::*;
static WINDOW: Stock = Stock::new(
    "gs_security_window.gd",
    &[
        "add",
        "_sum",
        "_maybe_sweep",
        "_evict_oldest",
        "clear_subject",
    ],
);
fn sum(window: &Obj, list: &mut VarArray, now: i64) -> f64 {
    let cutoff = now - (num(window, "window_sec") * 1000.) as i64;
    let mut total = 0.;
    let mut expired = 0;
    for pair in list.iter_shared() {
        let pair = pair.to::<VarArray>();
        if pair.at(0).to::<i64>() < cutoff {
            expired += 1;
            continue;
        }
        total += pair.at(1).to::<f64>()
    }
    if expired > 0 {
        let live = list
            .to_variant()
            .call("slice", vslice![expired])
            .to::<VarArray>();
        list.clear();
        list.extend_array(&live);
    }
    total
}
pub(super) fn clear(window: &mut Obj, subject: &GString) {
    if WINDOW.own(window) & 16 != 0 {
        window.call("clear_subject", vslice![*subject]);
        return;
    }
    table(window, "_entries").remove(subject);
    table(window, "_last_seen").remove(subject);
}
fn evict(window: &mut Obj) {
    let mut at = i64::MAX;
    let mut oldest = GString::new();
    for (key, value) in table(window, "_last_seen").iter_shared() {
        let when = value.to::<i64>();
        if when < at {
            at = when;
            oldest = key.stringify()
        }
    }
    if !oldest.is_empty() {
        clear(window, &oldest);
        increment(window, "_evicted")
    }
}
fn sweep(window: &mut Obj, now: i64) {
    if now - int(window, "_last_sweep_ms") < 30000 {
        return;
    }
    window.set("_last_sweep_ms", &now.to_variant());
    let seen = table(window, "_last_seen");
    for key in seen.keys_array().iter_shared() {
        if seen.at(&key).to::<i64>() < now - 900000 {
            clear(window, &key.stringify());
            increment(window, "_evicted")
        }
    }
}
fn count(window: &mut Obj, list: &mut VarArray, now: i64) -> f64 {
    if WINDOW.own(window) & 2 != 0 {
        return window.call("_sum", vslice![*list, now]).to();
    }
    sum(window, list, now)
}
pub(super) fn add(window: &mut Obj, subject: &GString, weight: f64, threshold: i64) -> f64 {
    let hooks = WINDOW.own(window);
    if hooks & 1 != 0 {
        return window
            .call("add", vslice![*subject, weight, threshold])
            .to();
    }
    let now = ticks();
    if hooks & 4 != 0 {
        window.call("_maybe_sweep", vslice![now]);
    } else {
        sweep(window, now)
    }
    let mut entries = table(window, "_entries");
    let mut list = entries
        .get(subject)
        .map(|row| row.to::<VarArray>())
        .unwrap_or_default();
    if list.is_empty() && entries.len() >= 4096 {
        if hooks & 8 != 0 {
            window.call("_evict_oldest", &[]);
        } else {
            evict(window)
        }
    }
    list.push(&varray![now, weight].to_variant());
    // The cap rises with a higher threshold, which could otherwise never trip.
    let cap = threshold.max(256) as usize;
    if list.len() > cap {
        list = list
            .to_variant()
            .call("slice", vslice![(list.len() - cap) as i64])
            .to();
        increment(window, "_dropped");
    }
    entries.set(subject, &list);
    table(window, "_last_seen").set(subject, now);
    count(window, &mut list, now)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimSecurityWindow {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimSecurityWindow {
    #[func(gd_self)]
    fn add(
        this: Gd<Self>,
        subject: GString,
        #[opt(default = 1.0)] weight: f64,
        #[opt(default = 0)] threshold: i64,
    ) -> f64 {
        let _entered = crate::stock::entered(&this, "add");
        add(&mut this.upcast(), &subject, weight, threshold)
    }
    #[func(gd_self)]
    fn peek(this: Gd<Self>, subject: GString) -> f64 {
        let mut window = this.upcast::<Object>();
        let Some(list) = table(&window, "_entries").get(&subject) else {
            return 0.;
        };
        count(&mut window, &mut list.to(), ticks())
    }
    #[func(gd_self)]
    fn clear_subject(this: Gd<Self>, subject: GString) {
        let _entered = crate::stock::entered(&this, "clear_subject");
        clear(&mut this.upcast(), &subject)
    }
    #[func(gd_self)]
    fn _sum(this: Gd<Self>, mut list: VarArray, now: i64) -> f64 {
        sum(&this.upcast(), &mut list, now)
    }
    #[func(gd_self)]
    fn _maybe_sweep(this: Gd<Self>, now: i64) {
        sweep(&mut this.upcast(), now)
    }
    #[func(gd_self)]
    fn _evict_oldest(this: Gd<Self>) {
        evict(&mut this.upcast())
    }
}
