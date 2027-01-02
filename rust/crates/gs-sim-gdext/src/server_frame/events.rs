use super::{Obj, nodes::GSSimServerFrameNode, whole};
use crate::any_dict::Opt;
use crate::stock::Stock;
use godot::classes::{Script, Time};
use godot::prelude::*;
static BUS: Stock = Stock::new("gs_event_bus.gd", &["fire"]);
thread_local! {static EVENT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/events/gs_event.gd").ok();}
fn increment(bus: &mut Obj, key: &str) -> i64 {
    let count = whole(bus, key) + 1;
    bus.set(key, &count.to_variant());
    count
}
fn run(bus: &mut Obj, name: &GString, data: VarDictionary) -> Option<Obj> {
    let event = EVENT.with(|script| {
        script
            .as_ref()?
            .clone()
            .call("new", vslice![*name, data])
            .try_to::<Obj>()
            .ok()
    })?;
    let count = increment(bus, "_fired_this_frame");
    increment(bus, "_total_fired");
    let cap = whole(bus, "max_events_per_frame");
    if cap > 0 && count > cap {
        increment(bus, "dropped_events");
        increment(bus, "_flood_unreported");
        let now = Time::singleton().get_ticks_msec() as i64;
        let last = whole(bus, "_flood_warned_ms");
        if last < 0 || now - last >= 10000 {
            bus.set("_flood_warned_ms", &now.to_variant());
            crate::log_line::line(
                "error",
                "events",
                "event flood: events dropped past max_events_per_frame (a hook firing the event it handles?)",
                &vdict! {"event"=>name.to_string(),"this_frame"=>count,"max_events_per_frame"=>cap,"dropped_since_last_error"=>whole(bus, "_flood_unreported"),"dropped_total"=>whole(bus, "dropped_events")},
            );
            bus.set("_flood_unreported", &0i64.to_variant());
        }
        return Some(event);
    }
    if bus.get("trace_events").booleanize() {
        crate::log_line::line(
            "trace",
            "events",
            "fire",
            &vdict! {"event"=>name.to_string()},
        );
    }
    for key in ["_pre_hooks", "_post_hooks"] {
        let Some(hooks) = bus.get(key).to::<VarDictionary>().get(name) else {
            continue;
        };
        let hooks = hooks.to::<godot::builtin::AnyArray>();
        for hook in hooks.iter_shared() {
            if let Ok(callback) = hook.try_to::<Callable>()
                && callback.is_valid()
            {
                callback.call(vslice![event]);
                if key == "_pre_hooks" && event.get("cancelled").booleanize() {
                    crate::log_line::line(
                        "debug",
                        "events",
                        "event cancelled",
                        &vdict! {"event"=>name.to_string(),"reason"=>&event.get("cancel_reason")},
                    );
                    bus.emit_signal("event_fired", vslice![event]);
                    return Some(event);
                }
            }
        }
    }
    bus.emit_signal("event_fired", vslice![event]);
    Some(event)
}
pub(super) fn fire(bus: &mut Obj, name: &str, data: VarDictionary) -> Option<Obj> {
    if BUS.own(bus) & 1 != 0 {
        return bus.call("fire", vslice![name, data]).try_to().ok();
    }
    run(bus, &GString::from(name), data)
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn fire(
        this: Gd<Self>,
        name: GString,
        #[opt(default=Opt(VarDictionary::new()))] data: Opt<VarDictionary>,
    ) -> Option<Obj> {
        run(&mut this.upcast(), &name, data.0)
    }
    #[func(gd_self)]
    fn notify(
        this: Gd<Self>,
        name: GString,
        #[opt(default=Opt(VarDictionary::new()))] data: Opt<VarDictionary>,
    ) {
        fire(&mut this.upcast(), &name.to_string(), data.0);
    }
}
