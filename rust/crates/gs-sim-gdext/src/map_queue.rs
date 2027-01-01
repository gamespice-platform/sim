//! Map I/O's ordered queue, link counters and target resolution. A delivery may enqueue
//! more work, cancel a relay's pending events or remove a target, so no queue borrow
//! survives a call into a map entity.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use crate::stock::Stock;

type Obj = Gd<Object>;

static ENTITY: Stock = Stock::new("gs_map_entity.gd", &["accept"]);
static IO: Stock = Stock::new(
    "gs_map_io.gd",
    &[
        "_flush",
        "_deliver",
        "_to_entity",
        "resolve",
        "ticks_for",
        "fire",
        "_enqueue",
    ],
);

fn number(v: &Variant) -> i64 {
    v.try_to_relaxed::<i64>().unwrap_or_default()
}

fn whole(io: &Obj, key: &str) -> i64 {
    number(&io.get(key))
}

fn increment(io: &mut Obj, key: &str) {
    let next = whole(io, key) + 1;
    io.set(key, &next.to_variant());
}

pub(crate) fn count(io: &Obj, table: &str, key: &Variant) {
    if let Ok(mut values) = io.get(table).try_to::<VarDictionary>() {
        let next = values.get(key).map_or(0, |v| number(&v)) + 1;
        values.set(key, next);
    }
}

fn field(row: &AnyDictionary, key: &str) -> Variant {
    row.get(key).unwrap_or_default()
}

fn array(value: &Variant) -> AnyArray {
    value
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

fn entity(value: &Variant) -> Option<Obj> {
    value.try_to::<Obj>().ok().filter(|of| ENTITY.extends(of))
}

fn living(value: Variant) -> Option<Obj> {
    value
        .try_to::<Obj>()
        .ok()
        .filter(|of| of.get("alive").booleanize())
}

fn callback(io: &Obj, name: &str) -> Option<Callable> {
    io.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(|f| f.is_valid())
}

pub(crate) fn ticks_for(io: &mut Obj, delay: f64) -> i64 {
    if IO.own(io) & 16 != 0 {
        return number(&io.call("ticks_for", &[delay.to_variant()]));
    }
    stock_ticks(io, delay)
}

pub(crate) fn stock_ticks(io: &Obj, delay: f64) -> i64 {
    ((delay * whole(io, "rate") as f64).round() as i64).max(0)
}

pub(crate) fn resolve(
    io: &mut Obj,
    target: GString,
    source: Variant,
    activator: Variant,
) -> VarArray {
    if IO.own(io) & 8 != 0 {
        let result = io.call("resolve", &[target.to_variant(), source, activator]);
        return crate::any_dict::array(array(&result));
    }
    resolve_stock(io, target, source, activator)
}

pub(crate) fn resolve_stock(
    io: &Obj,
    target: GString,
    source: Variant,
    activator: Variant,
) -> VarArray {
    let mut out = VarArray::new();
    let lower = target.to_string().to_lowercase();
    match lower.as_str() {
        "!self" | "!caller" => {
            if entity(&source).is_some() {
                out.push(&source);
            }
            return out;
        }
        "!activator" => {
            if entity(&activator).is_some() {
                out.push(&activator);
            }
            return out;
        }
        "!player" => return out,
        _ => {}
    }
    let wildcard = lower.contains('*');
    if !wildcard {
        let named = io.get("_by_name").call("get", &[lower.to_variant()]);
        for item in array(&named).iter_shared().filter_map(living) {
            out.push(&item.to_variant());
        }
        if !out.is_empty() {
            return out;
        }
    }
    for item in array(&io.get("entities")).iter_shared().filter_map(living) {
        let matches = if wildcard {
            let name = item.get("targetname").stringify();
            !name.is_empty() && name.matchn_glob(&target)
        } else {
            item.get("classname").to_string().to_lowercase() == lower
        };
        if matches {
            out.push(&item.to_variant());
        }
    }
    out
}

fn input_handler(handler: &Callable, args: &[Variant]) -> bool {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    ))]
    if let Some(result) = crate::zz::mechanics::input::dispatch(handler, args) {
        return result;
    }
    handler.call(args).booleanize()
}

fn deliver_to(
    io: &mut Obj,
    mut target: Obj,
    input: &Variant,
    param: &Variant,
    actor: &Variant,
    caller: &Variant,
) {
    let args = [
        target.to_variant(),
        input.clone(),
        param.clone(),
        actor.clone(),
        caller.clone(),
    ];
    if IO.own(io) & 4 != 0 {
        io.call("_to_entity", &args);
        return;
    }
    let class = target.get("classname").to_string().to_lowercase();
    let handlers = io.get("_handlers").call("get", &[class.to_variant()]);
    for handler in array(&handlers).iter_shared() {
        if let Ok(handler) = handler.try_to::<Callable>()
            && handler.is_valid()
            && input_handler(&handler, &args)
        {
            return;
        }
    }
    if !crate::map_entities::accept(io, &mut target, input, param, actor, caller) {
        let key = format!("{}|{}", class, input.to_string().to_lowercase());
        count(io, "unhandled", &key.to_variant());
    }
}

fn deliver(io: &mut Obj, event: &AnyDictionary) {
    if IO.own(io) & 2 != 0 {
        io.call("_deliver", &[event.to_variant()]);
        return;
    }
    let target = field(event, "target").stringify();
    let input = field(event, "input");
    let caller = field(event, "caller");
    let actor = field(event, "activator");
    let param = field(event, "param");
    if let Some(source) = entity(&caller) {
        count(io, "delivered_from", &source.get("index"));
    }
    let name = target.to_string();
    if let Some(index) = name.strip_prefix('#') {
        let index = GString::from(index).to_int();
        let target = io.get("_by_index").call("get", &[index.to_variant()]);
        if let Ok(mut target) = target.try_to::<Obj>() {
            crate::map_entities::accept(io, &mut target, &input, &param, &actor, &Variant::nil());
        }
        return;
    }
    increment(io, "delivered");
    let lower = name.to_lowercase();
    if lower == "!activator" || lower == "!player" {
        let mut to = actor.clone();
        if lower == "!player"
            && let Some(player) = callback(io, "player_fn")
        {
            to = player.call(&[]);
        }
        if let Some(target) = entity(&to) {
            deliver_to(io, target, &input, &param, &actor, &caller);
        } else if let Some(handler) = callback(io, "actor_fn") {
            handler.call(&[to, input, param, caller]);
        } else {
            count(
                io,
                "missing_callables",
                &format!("actor.{}", input.to_string().to_lowercase()).to_variant(),
            );
        }
        return;
    }
    let targets = resolve(io, target.clone(), caller.clone(), actor.clone());
    if targets.is_empty() {
        count(io, "unresolved", &target.to_variant());
    }
    for to in targets.iter_shared() {
        if let Ok(target) = to.try_to::<Obj>() {
            deliver_to(io, target, &input, &param, &actor, &caller);
        }
    }
}

pub(crate) fn flush(io: &mut Obj) {
    if IO.own(io) & 1 != 0 || !IO.extends(io) {
        io.call("_flush", &[]);
        return;
    }
    flush_stock(io);
}

pub(crate) fn flush_stock(io: &mut Obj) {
    if io.get("_running").booleanize() {
        return;
    }
    io.set("_running", &true.to_variant());
    loop {
        let queue = io.get("_queue");
        let rows = array(&queue);
        let Some(event) = rows.get(0).and_then(|v| v.try_to::<AnyDictionary>().ok()) else {
            break;
        };
        let now = whole(io, "now");
        if number(&field(&event, "due")) > now {
            break;
        }
        if whole(io, "_tick_events") >= whole(io, "max_events_per_tick") {
            increment(io, "loop_trips");
            godot_error!(
                "map.io: too many events at tick {now}, dropping due events from {} queued",
                rows.len()
            );
            let kept: VarArray = rows
                .iter_shared()
                .filter(|v| {
                    v.try_to::<AnyDictionary>()
                        .is_ok_and(|e| number(&field(&e, "due")) > now)
                })
                .collect();
            io.set("_queue", &kept.to_variant());
            break;
        }
        increment(io, "_tick_events");
        queue.call("pop_front", &[]);
        io.set("_current_depth", &field(&event, "depth"));
        deliver(io, &event);
    }
    io.set("_running", &false.to_variant());
}

struct Event {
    target: Variant,
    input: Variant,
    param: Variant,
    due: i64,
    activator: Variant,
    source: Variant,
    caller: Variant,
    depth: i64,
}

fn enqueue(io: &mut Obj, event: Event) {
    if IO.own(io) & 64 != 0 {
        io.call(
            "_enqueue",
            &[
                event.target,
                event.input,
                event.param,
                event.due.to_variant(),
                event.activator,
                event.source,
                event.caller,
                event.depth.to_variant(),
            ],
        );
        return;
    }
    enqueue_stock(io, event);
}

fn enqueue_stock(io: &mut Obj, event: Event) {
    let seq = whole(io, "_seq");
    increment(io, "_seq");
    let mut row = VarDictionary::new();
    row.set("due", event.due);
    row.set("seq", seq);
    row.set("target", &event.target);
    row.set("input", &event.input);
    row.set("param", &event.param);
    row.set("activator", &event.activator);
    row.set("source", &event.source);
    row.set("caller", &event.caller);
    row.set("depth", event.depth);
    let queue = io.get("_queue");
    let rows = array(&queue);
    // Upper bound: events due together keep the order they were emitted in.
    let (mut left, mut right) = (0, rows.len());
    while left < right {
        let mid = (left + right) / 2;
        let due = rows
            .at(mid)
            .try_to::<AnyDictionary>()
            .map_or(0, |r| number(&field(&r, "due")));
        if due <= event.due {
            left = mid + 1;
        } else {
            right = mid;
        }
    }
    queue.call("insert", &[(left as i64).to_variant(), row.to_variant()]);
}

pub(crate) fn fire(
    io: &mut Obj,
    source: Obj,
    output: GString,
    actor: Variant,
    param: GString,
) -> i64 {
    if IO.own(io) & 32 != 0 {
        return number(&io.call(
            "fire",
            &[
                source.to_variant(),
                output.to_variant(),
                actor,
                param.to_variant(),
            ],
        ));
    }
    fire_stock(io, source, output, actor, param)
}

pub(crate) fn fire_stock(
    io: &mut Obj,
    source: Obj,
    output: GString,
    actor: Variant,
    param: GString,
) -> i64 {
    let lower = output.to_string().to_lowercase();
    let links = source.get("links");
    let mut spent = Vec::new();
    let mut queued = 0;
    for value in array(&links).iter_shared() {
        let Ok(link) = value.try_to::<AnyDictionary>() else {
            continue;
        };
        let times = number(&field(&link, "times"));
        if times == 0 || field(&link, "output").to_string() != lower {
            continue;
        }
        let now = whole(io, "now");
        let delay = field(&link, "delay")
            .try_to_relaxed::<f64>()
            .unwrap_or_default();
        let due = now + ticks_for(io, delay);
        let depth = if due == now && io.get("_running").booleanize() {
            whole(io, "_current_depth") + 1
        } else {
            0
        };
        if depth > whole(io, "max_chain") {
            increment(io, "loop_trips");
            godot_warn!(
                "map.io: output chain dropped as a loop from {}: {output}",
                source.get("targetname")
            );
            continue;
        }
        let own = field(&link, "param");
        enqueue(
            io,
            Event {
                target: field(&link, "target"),
                input: field(&link, "input"),
                param: if own.to_string().is_empty() {
                    param.to_variant()
                } else {
                    own
                },
                due,
                activator: actor.clone(),
                source: source.to_variant(),
                caller: source.to_variant(),
                depth,
            },
        );
        queued += 1;
        if times > 0 {
            value.call("set", &["times".to_variant(), (times - 1).to_variant()]);
            if times == 1 {
                spent.push(value);
            }
        }
    }
    if !spent.is_empty() {
        let mut class = io.get("_entity_type").try_to::<Obj>().ok();
        for link in spent {
            links.call("erase", &[link]);
            if let Some(class) = class.as_mut() {
                increment(class, "state_rev");
            }
        }
    }
    queued
}

pub(crate) fn external(
    io: &mut Obj,
    target: GString,
    input: GString,
    param: GString,
    due: i64,
    actor: Variant,
) {
    enqueue(
        io,
        Event {
            target: target.to_variant(),
            input: input.to_variant(),
            param: param.to_variant(),
            due,
            activator: actor,
            source: Variant::nil(),
            caller: Variant::nil(),
            depth: 0,
        },
    );
}

pub(crate) fn schedule(io: &mut Obj, source: Obj, input: GString, param: GString, delay: f64) {
    let due = whole(io, "now") + ticks_for(io, delay);
    enqueue(
        io,
        Event {
            target: format!("#{}", whole(&source, "index")).to_variant(),
            input: input.to_variant(),
            param: param.to_variant(),
            due,
            activator: Variant::nil(),
            source: source.to_variant(),
            caller: Variant::nil(),
            depth: 0,
        },
    );
}

pub(crate) fn cancel(io: &mut Obj, source: Obj) -> i64 {
    let rows = array(&io.get("_queue"));
    let kept: VarArray = rows
        .iter_shared()
        .filter(|value| {
            let Ok(event) = value.try_to::<AnyDictionary>() else {
                return true;
            };
            field(&event, "source") != source.to_variant()
                || field(&event, "input").to_string().starts_with("__")
        })
        .collect();
    let removed = rows.len() - kept.len();
    io.set("_queue", &kept.to_variant());
    removed as i64
}
