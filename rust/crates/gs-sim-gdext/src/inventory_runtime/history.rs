//! Applying, predicting and rewinding. History keeps the document from before each
//! op, so a rewind restores a snapshot and never runs an inverse.
use super::grid::{Grid, number};
use super::ops::{Op, validate};
use super::perform::{pair, perform, restore};
use super::{Obj, fail, int, ok, record, success};
use crate::any_dict;
use crate::gs_combat::resolve::allow_address;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Script;
use godot::prelude::*;

static MANAGER: Stock = Stock::new(
    "gs_inv_manager.gd",
    &["apply", "rollback", "confirm", "adopt"],
);
static DOCUMENT: Stock = Stock::new("gs_inv_doc.gd", &["adopt"]);

/// The oldest snapshot goes first; a rewind past it is refused.
const KEPT: usize = 64;
const CHANNEL: &str = "inventory";

thread_local! {
    static LOG: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_core/core/gs_log.gd").ok();
    static OP: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_inventory/core/gs_inv_op.gd").ok();
}

fn log(level: &str, message: &str, data: &VarDictionary) {
    if let Some(mut logger) = LOG.with(Clone::clone) {
        logger.call(level, vslice![CHANNEL, message, *data]);
    }
}
fn why(result: &Variant, field: &str) -> Variant {
    result
        .try_to::<Obj>()
        .ok()
        .and_then(|result| result.get("error").try_to::<Obj>().ok())
        .map_or_else(Variant::nil, |error| error.get(field))
}
fn list(manager: &Obj, field: &str) -> VarArray {
    manager
        .get(field)
        .try_to::<AnyArray>()
        .map(any_dict::array)
        .unwrap_or_default()
}
fn operations(manager: &Obj, field: &str) -> Vec<Obj> {
    list(manager, field)
        .iter_shared()
        .filter_map(|value| match field {
            "_history" => any_dict::element(&value).get("op")?.try_to().ok(),
            _ => value.try_to().ok(),
        })
        .collect()
}
/// Where an op is in the history, newest first and by identity: two ops with the
/// same content are two ops.
fn position(history: &[Obj], op: &Obj) -> Option<usize> {
    history
        .iter()
        .rposition(|held| held.instance_id() == op.instance_id())
}
fn tell(manager: &mut Obj, signal: &str, op: &Obj, result: &Variant) {
    manager.emit_signal(signal, vslice![*op, *result]);
}
fn refuse(manager: &mut Obj, op: &Obj, result: Variant) -> Variant {
    note_refusal(op, &result);
    tell(manager, "refused", op, &result);
    result
}
fn note_refusal(op: &Obj, result: &Variant) {
    const DEBUG: i64 = 1;
    let heard = LOG.with(Clone::clone).is_some_and(|mut logger| {
        logger
            .call("enabled", vslice![DEBUG, CHANNEL])
            .booleanize()
    });
    if heard {
        log(
            "debug",
            "inventory operation refused",
            &vdict! {
                "actor" => &op.get("actor"), "op" => &op.get("kind"),
                "code" => &why(result, "code"), "why" => &why(result, "message")
            },
        );
    }
}

fn load(manager: &Obj, document: &VarDictionary) -> Variant {
    let Ok(mut doc) = manager.get("doc").try_to::<Obj>() else {
        return fail("state", "the inventory is not set up", "");
    };
    let catalogue = manager.get("catalogue").try_to::<Obj>().ok();
    if DOCUMENT.own(&doc) != 0 {
        return doc.call("adopt", vslice![*document, catalogue]);
    }
    restore(&mut doc, document, catalogue.as_ref())
}

/// Performs a validated op and keeps the document from before it.
fn commit(manager: &mut Obj, op: &Obj) -> Variant {
    let (Some(mut grid), Ok(mut doc)) =
        (Grid::open(manager), manager.get("doc").try_to::<Obj>())
    else {
        return fail("state", "the inventory is not set up", "");
    };
    let before = record(&mut doc);
    let state = any_dict::element(&op.get("state"));
    let result = perform(&mut grid, &Op::read(op), &state);
    if !ok(&result) {
        load(manager, &before);
        log(
            "error",
            "an inventory operation failed after it had been validated",
            &vdict! {
                "actor" => &op.get("actor"), "op" => &op.get("kind"),
                "why" => &why(&result, "message")
            },
        );
        return result;
    }
    let history = manager.get("_history");
    history.call(
        "append",
        &[vdict! {"op" => &op.to_variant(), "before" => &before}.to_variant()],
    );
    for _ in KEPT..list(manager, "_history").len() {
        history.call("remove_at", vslice![0i64]);
    }
    result
}

/// Validates and commits, and never sends, limits or announces.
fn reapply(manager: &mut Obj, op: &Obj) -> Variant {
    let result = validate(manager, op);
    if ok(&result) {
        commit(manager, op)
    } else {
        result
    }
}

/// `GSInvManager.apply` itself.
pub(super) fn run(manager: &mut Obj, op: &mut Obj, actor: &StringName) -> Variant {
    op.set("actor", &actor.to_variant());
    if let Ok(mut limiter) = manager.get("_limiter").try_to::<Obj>()
        && !manager
            .get("unlimited_actors")
            .to::<Array<StringName>>()
            .contains(actor)
        && !allow_address(&mut limiter, &GString::from(actor))
    {
        let result = fail("rate_limited", "too many inventory operations", "");
        return refuse(manager, op, result);
    }
    if let Ok(veto) = manager.get("may_apply").try_to::<Callable>()
        && veto.is_valid()
        && !veto.call(vslice![*op, manager.get("doc")]).booleanize()
    {
        let result = fail("forbidden", "the game refused that", "");
        return refuse(manager, op, result);
    }
    let result = validate(manager, op);
    if !ok(&result) {
        return refuse(manager, op, result);
    }
    let result = commit(manager, op);
    if !ok(&result) {
        tell(manager, "refused", op, &result);
        return result;
    }
    if !manager.get("authoritative").booleanize() {
        manager.get("_pending").call("append", vslice![*op]);
        if let Ok(send) = manager.get("send_fn").try_to::<Callable>()
            && send.is_valid()
        {
            send.call(vslice![op_dictionary(op)]);
        }
    }
    tell(manager, "applied", op, &result);
    result
}

/// Lands a server's op underneath the predictions still in flight.
pub(super) fn run_authoritative(manager: &mut Obj, op: &mut Obj, actor: &StringName) -> Variant {
    op.set("actor", &actor.to_variant());
    let first = operations(manager, "_pending").into_iter().next();
    let history = operations(manager, "_history");
    let from = first.as_ref().and_then(|first| position(&history, first));
    if let Some(from) = from {
        let (_, landed) = rebuild(manager, from, None, Some(&*op));
        if ok(&landed) {
            tell(manager, "applied", op, &landed);
        } else {
            refuse(manager, op, landed.clone());
        }
        manager.emit_signal("reloaded", &[]);
        return landed;
    }
    if first.is_some() {
        log(
            "warn",
            "an authoritative op arrived with more in flight than is kept; applied on top",
            &vdict! {
                "pending" => list(manager, "_pending").len() as i64, "kept" => KEPT as i64
            },
        );
    }
    let result = validate(manager, op);
    if !ok(&result) {
        return refuse(manager, op, result);
    }
    let result = commit(manager, op);
    let signal = if ok(&result) { "applied" } else { "refused" };
    tell(manager, signal, op, &result);
    result
}

/// Goes back to before `from` and plays everything after it again except `skip`:
/// what the server decided, then `extra`, then the predictions.
fn rebuild(
    manager: &mut Obj,
    from: usize,
    skip: Option<&Obj>,
    extra: Option<&Obj>,
) -> (Array<VarDictionary>, Variant) {
    let rows = list(manager, "_history");
    let tail = operations(manager, "_history").split_off(from);
    let pending = operations(manager, "_pending");
    let (predicted, decided): (Vec<Obj>, Vec<Obj>) = tail
        .into_iter()
        .filter(|op| skip.is_none_or(|skip| skip.instance_id() != op.instance_id()))
        .partition(|op| position(&pending, op).is_some());
    let before = any_dict::element(&rows.at(from));
    let before = before
        .get("before")
        .map(|v| any_dict::element(&v))
        .unwrap_or_default();
    load(manager, &before);
    manager
        .get("_history")
        .call("resize", vslice![from as i64]);
    for op in decided {
        let result = reapply(manager, &op);
        if !ok(&result) {
            log(
                "warn",
                "a decided inventory op no longer applies after a rewind",
                &vdict! {"op" => &op.get("kind"), "why" => &why(&result, "message")},
            );
        }
    }
    let landed = extra.map_or_else(|| success(&Variant::nil()), |op| reapply(manager, op));
    let mut dropped = Array::new();
    for op in predicted {
        let result = reapply(manager, &op);
        if !ok(&result) {
            manager.get("_pending").call("erase", vslice![op]);
            dropped.push(&op_dictionary(&op));
            note_refusal(&op, &result);
            tell(manager, "dropped", &op, &result);
        }
    }
    (dropped, landed)
}

/// Undoes one op and plays what came after it again; answers what no longer applies.
pub(super) fn undo(manager: &mut Obj, wanted: &VarDictionary) -> Array<VarDictionary> {
    let pending = operations(manager, "_pending");
    let mut target = matching(&pending, wanted);
    if let Some(index) = target {
        manager
            .get("_pending")
            .call("remove_at", vslice![index as i64]);
    }
    let history = operations(manager, "_history");
    let op = match target.take() {
        Some(index) => pending[index].clone(),
        None if manager.get("authoritative").booleanize() => {
            let Some(op) = history
                .iter()
                .rfind(|op| same_dictionary(&op_dictionary(op), wanted))
            else {
                return Array::new();
            };
            op.clone()
        }
        None => return Array::new(),
    };
    let Some(mut from) = position(&history, &op) else {
        log(
            "warn",
            "a rollback reached past the kept history; the document needs replacing",
            &vdict! {"kept" => KEPT as i64},
        );
        return Array::new();
    };
    if let Some(first) = operations(manager, "_pending").first()
        && let Some(at) = position(&history, first)
    {
        from = from.min(at);
    }
    let (dropped, _) = rebuild(manager, from, Some(&op), None);
    manager.emit_signal("reloaded", &[]);
    dropped
}

fn matching(ops: &[Obj], wanted: &VarDictionary) -> Option<usize> {
    ops.iter()
        .position(|op| same_dictionary(&op_dictionary(op), wanted))
}

/// The server took a prediction: it is no longer in flight.
pub(super) fn settle(manager: &Obj, wanted: &VarDictionary) {
    if let Some(index) = matching(&operations(manager, "_pending"), wanted) {
        manager
            .get("_pending")
            .call("remove_at", vslice![index as i64]);
    }
}

/// Replaces the document and forgets what was in flight on the old one.
pub(super) fn replace(manager: &mut Obj, document: &VarDictionary) -> Variant {
    let result = load(manager, document);
    if ok(&result) {
        for field in ["_pending", "_history"] {
            manager.get(field).call("clear", &[]);
        }
        manager.emit_signal("reloaded", &[]);
    }
    result
}

// --- For native callers: a game's own method where it has one

pub(crate) fn apply(manager: &mut Obj, op: &mut Obj, actor: &StringName) -> Variant {
    if MANAGER.own(manager) & 1 != 0 {
        return manager.call("apply", vslice![*op, *actor]);
    }
    run(manager, op, actor)
}
pub(crate) fn rollback(manager: &mut Obj, op: &VarDictionary) {
    if MANAGER.own(manager) & 2 != 0 {
        manager.call("rollback", vslice![*op]);
    } else {
        undo(manager, op);
    }
}
pub(crate) fn confirm(manager: &mut Obj, op: &VarDictionary) {
    if MANAGER.own(manager) & 4 != 0 {
        manager.call("confirm", vslice![*op]);
    } else {
        settle(manager, op);
    }
}
pub(crate) fn adopt(manager: &mut Obj, document: &VarDictionary) -> Variant {
    if MANAGER.own(manager) & 8 != 0 {
        return manager.call("adopt", vslice![*document]);
    }
    replace(manager, document)
}

// --- The op as plain data

/// The actor is left out: only the receiver may say who sent an op.
pub(super) fn op_dictionary(op: &Obj) -> VarDictionary {
    let cell = op.get("to_cell").to::<Vector2i>();
    let text = |field: &str| op.get(field).stringify();
    let state = any_dict::element(&op.get("state")).duplicate_deep();
    vdict! {
        "kind" => number(op, "kind"),
        "from" => &text("from_container"),
        "from_uid" => number(op, "from_uid"),
        "to" => &text("to_container"),
        "cell" => &varray![i64::from(cell.x), i64::from(cell.y)],
        "rotated" => op.get("to_rotated").booleanize(),
        "to_uid" => number(op, "to_uid"),
        "count" => number(op, "count"),
        "item" => &text("item"),
        "state" => &state
    }
}

/// An op from the wire or a log; anything malformed takes the field's default.
pub(crate) fn operation(d: &VarDictionary) -> Option<Obj> {
    let mut op = OP
        .with(Clone::clone)?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    for (key, field, default) in [
        ("kind", "kind", 0),
        ("from_uid", "from_uid", 0),
        ("to_uid", "to_uid", 0),
        ("count", "count", 1),
    ] {
        let value = d.get(key).map_or(default, |v| int(&v));
        op.set(field, &value.to_variant());
    }
    for (key, field) in [
        ("from", "from_container"),
        ("to", "to_container"),
        ("item", "item"),
    ] {
        let value = d
            .get(key)
            .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
        op.set(field, &value.to_variant());
    }
    if let Some(cell) = d.get("cell").and_then(|v| pair(&v)) {
        op.set("to_cell", &cell.to_variant());
    }
    let rotated = d.get("rotated").is_some_and(|v| v.booleanize());
    op.set("to_rotated", &rotated.to_variant());
    let state = d
        .get("state")
        .map(|v| any_dict::element(&v).duplicate_deep())
        .unwrap_or_default();
    op.set("state", &state.to_variant());
    Some(op)
}

/// `GSValue.same`: JSON gives numbers back as floats and names as strings.
fn same(a: &Variant, b: &Variant) -> bool {
    let number = |v: &Variant| match v.get_type() {
        VariantType::INT => Some(v.to::<i64>() as f64),
        VariantType::FLOAT => Some(v.to::<f64>()),
        VariantType::BOOL => Some(f64::from(u8::from(v.booleanize()))),
        _ => None,
    };
    let text = |v: &Variant| {
        matches!(v.get_type(), VariantType::STRING | VariantType::STRING_NAME)
            .then(|| v.stringify())
    };
    if a.get_type() == b.get_type() {
        return a == b;
    }
    if let (Some(a), Some(b)) = (number(a), number(b)) {
        return a == b;
    }
    matches!((text(a), text(b)), (Some(a), Some(b)) if a == b)
}
fn same_dictionary(a: &VarDictionary, b: &VarDictionary) -> bool {
    a.len() == b.len()
        && a.iter_shared()
            .all(|(key, value)| b.get(&key).is_some_and(|other| same(&value, &other)))
}
