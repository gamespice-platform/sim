//! `GSSimFrameCost`: the sums behind gs-core's `GSFrameCost` (what each system and physics query cost this frame, and
//! the traced spans). The rows stay in the script's own tables, which other native code writes as well; the spans,
//! which only grow while a frame runs, are kept here.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use godot::builtin::AnyDictionary;
use godot::classes::{Script, Time};
use godot::prelude::*;

pub(crate) const SCRIPT: &str = "res://addons/gs_core/profile/gs_frame_cost.gd";

/// Spans as start, end, name id triples; an id indexes `names`, which only grows, so ids hold across frames.
#[derive(Default)]
struct Spans {
    events: Vec<i64>,
    ids: HashMap<String, i64>,
    names: Vec<String>,
}

static SPANS: Mutex<Option<Spans>> = Mutex::new(None);

fn spans() -> MutexGuard<'static, Option<Spans>> {
    SPANS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps one span for the profiler's trace; the script holds no span list of its own.
pub(crate) fn trace(name: String, start: i64, usec: i64) {
    let mut held = spans();
    let kept = held.get_or_insert_with(Spans::default);
    let id = match kept.ids.get(&name) {
        Some(id) => *id,
        None => {
            let id = kept.names.len() as i64;
            kept.ids.insert(name.clone(), id);
            kept.names.push(name);
            id
        }
    };
    kept.events.extend([start, start + usec, id]);
}

fn row(of: Option<Variant>) -> [i64; 3] {
    let row = of
        .and_then(|v| v.try_to::<PackedInt64Array>().ok())
        .unwrap_or_default();
    let at = |i: usize| row.get(i).unwrap_or_default();
    [at(0), at(1), at(2)]
}

/// `{ms, calls, worst_ms}` of one row.
fn told(row: [i64; 3]) -> VarDictionary {
    let mut out = VarDictionary::new();
    out.set("ms", row[0] as f64 / 1000.0);
    out.set("calls", row[1]);
    out.set("worst_ms", row[2] as f64 / 1000.0);
    out
}

fn table(of: &Gd<Script>, name: &str) -> VarDictionary {
    of.get(name).try_to::<VarDictionary>().unwrap_or_default()
}

/// `GSFrameCost.add_usec`, for native code that holds the script.
pub(crate) fn add_usec(script: &Gd<Object>, system: &StringName, usec: i64, what: &str) {
    if !script.get("enabled").booleanize() {
        return;
    }
    if script.get("trace").booleanize() {
        let now = Time::singleton().get_ticks_usec() as i64;
        trace(system.to_string(), now - usec, usec);
    }
    let table = |name: &str| {
        script
            .get(name)
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    };
    GSSimFrameCost::charge(
        table("_rows"),
        table("_what"),
        system.clone(),
        usec,
        what.into(),
    );
}

/// What one frame reported: its systems, queries and spans, empty while reporting is off.
pub(crate) fn drain(script: &Gd<Script>) -> [VarDictionary; 3] {
    let on = |name: &str| script.get(name).booleanize();
    let (systems, queries) = if on("enabled") {
        (
            GSSimFrameCost::take(table(script, "_rows"), table(script, "_what")),
            GSSimFrameCost::take_queries(table(script, "_queries")),
        )
    } else {
        (VarDictionary::new(), VarDictionary::new())
    };
    let events = if on("trace") {
        GSSimFrameCost::take_events()
    } else {
        VarDictionary::new()
    };
    [systems, queries, events]
}

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimFrameCost {}

#[godot_api]
impl GSSimFrameCost {
    /// Charges `usec` to `system` in the script's `rows`; `what` names the worst call.
    #[func]
    fn charge(
        mut rows: VarDictionary,
        mut what_of: VarDictionary,
        system: StringName,
        usec: i64,
        what: GString,
    ) {
        crate::calls::hit("GSSimFrameCost.charge");
        let mut had = row(rows.get(&system));
        had[0] += usec;
        had[1] += 1;
        if usec >= had[2] {
            had[2] = usec;
            if !what.is_empty() {
                what_of.set(&system, &what);
            }
        }
        rows.set(&system, &PackedInt64Array::from(had));
    }

    /// Records a span of `usec` from `start` under `name`.
    #[func]
    fn span(name: StringName, start: i64, usec: i64) {
        crate::calls::hit("GSSimFrameCost.span");
        trace(name.to_string(), start, usec);
    }

    /// Counts `count` physics queries of `kind` made by `system` since `since`; traced as a span named "q.<kind>".
    #[func]
    fn query(
        mut queries: VarDictionary,
        system: StringName,
        kind: StringName,
        since: i64,
        count: i64,
        traced: bool,
    ) {
        crate::calls::hit("GSSimFrameCost.query");
        let usec = Time::singleton().get_ticks_usec() as i64 - since;
        let key = if system.is_empty() {
            StringName::from("unattributed")
        } else {
            system
        };
        let kinds = queries
            .get(&key)
            .and_then(|v| v.try_to::<VarDictionary>().ok());
        let mut kinds = kinds.unwrap_or_else(|| {
            let fresh = VarDictionary::new();
            queries.set(&key, &fresh);
            fresh
        });
        let had = row(kinds.get(&kind));
        let now = [had[0] + usec, had[1] + count, had[2].max(usec)];
        kinds.set(&kind, &PackedInt64Array::from(now));
        if traced {
            trace(format!("q.{kind}"), since, usec);
        }
    }

    /// The frame's costs as {system: {ms, calls, worst_ms, what}}; the tables are emptied for the next.
    #[func]
    fn take(mut rows: VarDictionary, mut what_of: VarDictionary) -> VarDictionary {
        crate::calls::hit("GSSimFrameCost.take");
        let mut out = VarDictionary::new();
        for (system, value) in rows.iter_shared() {
            let mut one = told(row(Some(value)));
            let what = what_of.get(&system).unwrap_or_else(|| "".to_variant());
            one.set("what", &what);
            out.set(&system, &one);
        }
        rows.clear();
        what_of.clear();
        out
    }

    /// The frame's queries as {system: {kind: {ms, calls, worst_ms}}}; the table is emptied.
    #[func]
    fn take_queries(mut queries: VarDictionary) -> VarDictionary {
        crate::calls::hit("GSSimFrameCost.take_queries");
        let mut out = VarDictionary::new();
        for (system, by_kind) in queries.iter_shared() {
            let mut kinds = VarDictionary::new();
            if let Ok(by_kind) = by_kind.try_to::<AnyDictionary>() {
                for (kind, value) in by_kind.iter_shared() {
                    kinds.set(&kind, &told(row(Some(value))));
                }
            }
            out.set(&system, &kinds);
        }
        queries.clear();
        out
    }

    /// The frame's spans as {events, names}; the spans are emptied, the names stay.
    #[func]
    fn take_events() -> VarDictionary {
        crate::calls::hit("GSSimFrameCost.take_events");
        let mut held = spans();
        let kept = held.get_or_insert_with(Spans::default);
        let events = PackedInt64Array::from(kept.events.as_slice());
        kept.events.clear();
        let names: Array<StringName> = kept
            .names
            .iter()
            .map(|name| StringName::from(name.as_str()))
            .collect();
        let mut out = VarDictionary::new();
        out.set("events", &events);
        out.set("names", &names);
        out
    }

    /// Drops the spans of the frame in progress.
    #[func]
    fn drop_events() {
        crate::calls::hit("GSSimFrameCost.drop_events");
        if let Some(kept) = spans().as_mut() {
            kept.events.clear();
        }
    }

    /// Spans waiting to be taken.
    #[func]
    fn pending_events() -> i64 {
        crate::calls::hit("GSSimFrameCost.pending_events");
        spans().as_ref().map_or(0, |s| s.events.len() as i64 / 3)
    }
}
