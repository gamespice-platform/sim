//! The tracker's script owns the session and store. Native readers settle
//! held values before changing them, then notify listeners after the write.
use super::GSSimStatTally;
use crate::{
    any_dict::element,
    game_frame::{float, num, obj},
    stock::Stock,
};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;
static TRACKER: Stock = Stock::new(
    "gs_stats_tracker.gd",
    &[
        "record",
        "record_later",
        "_settle",
        "_cell_dims",
        "_holdable",
        "apply_pending",
        "_within_rate",
    ],
);
static TALLY: Stock = Stock::new(
    "gs_stats_tally.gd",
    &[
        "hold", "settle", "announce", "_tell", "_starts", "add_kind", "_key", "kind_of", "slot_of",
    ],
);
static SCHEMA: Stock = Stock::new("gs_stats_schema.gd", &["find", "_reindex"]);
static VALUE: Stock = Stock::new("gs_stats_values.gd", &["record", "get_value"]);
static DEF: Stock = Stock::new("gs_stats_def.gd", &["misfit", "merge"]);

fn dict(owner: &Obj, field: &str) -> AnyDictionary {
    owner
        .get(field)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}
pub(super) fn stat(schema: &mut Obj, id: &StringName) -> Option<Obj> {
    if !SCHEMA.extends(schema) || SCHEMA.own(schema) != 0 {
        return schema.call("find", vslice![id]).try_to().ok();
    }
    let stats = schema.get("stats").try_to::<AnyArray>().ok()?;
    let mut index = schema.get("_by_id").to::<VarDictionary>();
    if num(schema, "_indexed_count") != stats.len() as f64 {
        index.clear();
        for def in stats.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
            index.set(&def.get("id"), &def.to_variant());
        }
        schema.set("_indexed_count", &(stats.len() as i64).to_variant());
    }
    index.get(id)?.try_to().ok()
}
pub(crate) fn declared(tracker: &Obj, id: &StringName) -> bool {
    obj(tracker, "schema").is_some_and(|mut schema| stat(&mut schema, id).is_some())
}

fn native(tally: &Obj) -> Option<Gd<GSSimStatTally>> {
    if !TALLY.extends(tally) || TALLY.own(tally) != 0 {
        return None;
    }
    tally.get("sim").try_to().ok()
}

fn emit(tracker: &Obj, tally: &Obj, fresh: PackedFloat64Array) {
    let signal = Signal::from_object_signal(tracker, "recorded");
    if fresh.is_empty() || signal.connections().is_empty() {
        return;
    }
    let (Ok(players), Ok(names)) = (
        tally.get("_players").try_to::<AnyArray>(),
        tally.get("_names").try_to::<PackedStringArray>(),
    ) else {
        return;
    };
    for row in fresh.as_slice().chunks_exact(3) {
        if let (Some(player), Some(name)) =
            (players.get(row[0] as usize), names.get(row[1] as usize))
        {
            signal.emit(vslice![player, StringName::from(&name), row[2]]);
        }
    }
}

pub(crate) fn announce(tracker: &mut Obj) {
    if !TRACKER.extends(tracker) || TRACKER.own(tracker) & 32 != 0 {
        tracker.call("apply_pending", &[]);
        return;
    }
    let Some(mut tally) = obj(tracker, "_tally") else {
        return;
    };
    let Some(mut sim) = native(&tally) else {
        tally.call(
            "announce",
            vslice![Signal::from_object_signal(tracker, "recorded")],
        );
        return;
    };
    let fresh = sim.bind_mut().fresh();
    emit(tracker, &tally, fresh);
}

pub(crate) fn settle(tracker: &mut Obj, id: &StringName) {
    let Some(mut tally) = obj(tracker, "_tally") else {
        return;
    };
    let mut held = tally.get("_held").to::<Dictionary<StringName, bool>>();
    if !held.contains_key(id) {
        return;
    }
    if TRACKER.own(tracker) & 4 != 0 {
        tracker.call("_settle", vslice![id]);
        return;
    }
    let Some(mut sim) = native(&tally) else {
        if let Some(row) = dict(tracker, "_players").get(id).map(|row| element(&row)) {
            tally.call(
                "settle",
                vslice![
                    id,
                    row.at("session"),
                    row.at("delta"),
                    Signal::from_object_signal(tracker, "recorded")
                ],
            );
        }
        return;
    };
    let Some(slot) = dict(&tally, "_slots")
        .get(id)
        .and_then(|v| v.try_to::<i64>().ok())
    else {
        return;
    };
    let Some(row) = dict(tracker, "_players").get(id).map(|row| element(&row)) else {
        return;
    };
    let (Some(session), Some(delta)) = (
        row.get("session").and_then(|s| s.try_to::<Obj>().ok()),
        row.get("delta").and_then(|s| s.try_to::<Obj>().ok()),
    ) else {
        return;
    };
    held.remove(id);
    let (fresh, sums) = {
        let mut tally = sim.bind_mut();
        (tally.fresh_of(slot), tally.settle(slot))
    };
    let names = tally.get("_names").to::<PackedStringArray>();
    let cells = tally.get("_is_cell").to::<PackedByteArray>();
    for row in sums.as_slice().chunks_exact(3) {
        let index = row[0] as usize;
        let Some(name) = names.get(index) else {
            continue;
        };
        let is_cell = cells.get(index) == Some(1);
        let key = if is_cell {
            name.to_variant()
        } else {
            StringName::from(&name).to_variant()
        };
        let field = if is_cell { "cells" } else { "values" };
        session
            .get(field)
            .to::<VarDictionary>()
            .set(&key, &row[1].to_variant());
        delta
            .get(field)
            .to::<VarDictionary>()
            .set(&key, &row[2].to_variant());
    }
    emit(tracker, &tally, fresh)
}

pub(crate) fn session(tracker: &mut Obj, id: &StringName) -> Option<Obj> {
    if !TRACKER.extends(tracker) || TRACKER.own(tracker) & 4 != 0 {
        return tracker.call("session_values", vslice![id]).try_to().ok();
    }
    settle(tracker, id);
    dict(tracker, "_players")
        .get(id)
        .and_then(|row| element(&row).get("session"))
        .and_then(|v| v.try_to().ok())
}

fn valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

fn cells(tracker: &Obj, def: &Obj, dims: &VarDictionary) -> PackedStringArray {
    let context = dict(tracker, "_context");
    let id = def.get("id").stringify();
    let mut out = PackedStringArray::new();
    for axis in def.get("breakdowns").to::<PackedStringArray>().as_slice() {
        let value = dims
            .get(axis)
            .or_else(|| dims.get(&StringName::from(axis)))
            .or_else(|| context.get(axis))
            .map_or_else(String::new, |v| v.to_string());
        if valid(&value) {
            out.push(&GString::from(format!("{id}|{axis}:{value}").as_str()));
        }
    }
    out
}

fn merge(values: &Obj, key: &Variant, field: &str, kind: i64, value: f64) -> f64 {
    let mut data = values.get(field).to::<VarDictionary>();
    let next = data.get(key).map_or(value, |v| {
        let old = float(&v);
        match kind {
            0 => old + value,
            2 => old.max(value),
            3 => old.min(value),
            _ => value,
        }
    });
    data.set(key, &next.to_variant());
    next
}

pub(crate) fn record(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
) -> Option<f64> {
    if !TRACKER.extends(tracker)
        || TRACKER.own(tracker) & 0x4d != 0
        || !tracker.get("_started").booleanize()
        || tracker.get("log_events").booleanize()
        || !value.is_finite()
    {
        return None;
    }
    let def = stat(&mut obj(tracker, "schema")?, stat_id)?;
    if !DEF.extends(&def)
        || DEF.own(&def) != 0
        || !def.get("derived").is_nil()
        || num(&def, "max_rate") > 0.
    {
        return None;
    }
    if let Some(tally) = obj(tracker, "_tally")
        && dict(&tally, "_held").contains_key(id)
    {
        let Some(sim) = native(&tally) else {
            return None;
        };
        let slot = dict(&tally, "_slots").get(id)?.to::<i64>();
        let key = dict(&tally, "_keys")
            .get(&GString::from(stat_id))
            .map_or(-1, |v| v.to::<i64>());
        if sim.bind().holds(slot, key) {
            settle(tracker, id)
        }
    }
    let row = element(&dict(tracker, "_players").get(id)?);
    let session = row.get("session")?.try_to::<Obj>().ok()?;
    let delta = row.get("delta")?.try_to::<Obj>().ok()?;
    if !VALUE.extends(&session)
        || VALUE.own(&session) != 0
        || !VALUE.extends(&delta)
        || VALUE.own(&delta) != 0
    {
        return None;
    }
    match num(&def, "value_type") as i64 {
        1 if value.fract() != 0. => return None,
        2 if value < 0. => return None,
        3 if value != 0. && value != 1. => return None,
        _ => {}
    }
    let kind = num(&def, "kind") as i64;
    let next = dict(&session, "values").get(stat_id).map_or(value, |held| {
        let old = float(&held);
        match kind {
            0 => old + value,
            2 => old.max(value),
            3 => old.min(value),
            _ => value,
        }
    });
    if (def.get("has_min").booleanize() && next < num(&def, "min_value"))
        || (def.get("has_max").booleanize() && next > num(&def, "max_value"))
    {
        return None;
    }
    let keys = cells(tracker, &def, dims);
    for target in [&session, &delta] {
        merge(target, &stat_id.to_variant(), "values", kind, value);
        for key in keys.as_slice() {
            merge(target, &key.to_variant(), "cells", kind, value);
        }
    }
    tracker.emit_signal("recorded", vslice![id, stat_id, next]);
    Some(next)
}

fn key(tally: &mut Obj, name: &GString, cell: bool) -> i64 {
    let mut keys = tally.get("_keys").to::<Dictionary<GString, i64>>();
    if let Some(index) = keys.get(name) {
        return index;
    }
    let mut names = tally.get("_names").to::<PackedStringArray>();
    let mut kinds = tally.get("_is_cell").to::<PackedByteArray>();
    let index = names.len() as i64;
    names.push(name);
    kinds.push(u8::from(cell));
    keys.set(name, index);
    tally.set("_names", &names.to_variant());
    tally.set("_is_cell", &kinds.to_variant());
    index
}

fn add_kind(
    tally: &mut Obj,
    sim: &mut Gd<GSSimStatTally>,
    def: Obj,
    stat: &StringName,
    tag: &GString,
    cells: PackedStringArray,
) -> i64 {
    let indices = cells
        .as_slice()
        .iter()
        .map(|name| key(tally, name, true))
        .collect();
    let index = key(tally, &GString::from(stat), false);
    let kind = sim.bind_mut().add_stat(def, index, indices);
    let mut kinds = tally
        .get("_kinds")
        .to::<Dictionary<StringName, VarDictionary>>();
    let mut entries = kinds.get(stat).unwrap_or_default();
    entries.set(tag, kind);
    kinds.set(stat, &entries);
    tally
        .get("_kind_stats")
        .to::<Array<StringName>>()
        .push(stat);
    tally
        .get("_kind_cells")
        .to::<Array<PackedStringArray>>()
        .push(&cells);
    tally.set(
        "_kind_count",
        &((num(tally, "_kind_count") as i64 + 1).to_variant()),
    );
    kind
}

fn starts(tally: &Obj, kind: i64, values: &Obj) -> PackedFloat64Array {
    let stat = tally
        .get("_kind_stats")
        .to::<Array<StringName>>()
        .at(kind as usize);
    let cells = tally
        .get("_kind_cells")
        .to::<Array<PackedStringArray>>()
        .at(kind as usize);
    let held = dict(values, "cells");
    let mut out = PackedFloat64Array::new();
    out.push(dict(values, "values").get(&stat).map_or(0., |v| float(&v)));
    for cell in cells.as_slice() {
        out.push(held.get(cell).map_or(0., |v| float(&v)));
    }
    out
}

pub(crate) fn handles(
    tally: &Obj,
    id: &StringName,
    stat: &StringName,
    tag: &GString,
) -> (i64, i64) {
    let player = dict(tally, "_slots").get(id).map_or(-1, |v| v.to::<i64>());
    let kind = dict(tally, "_kinds")
        .get(stat)
        .and_then(|v| element(&v).get(tag))
        .map_or(-1, |v| v.to::<i64>());
    (player, kind)
}

pub(crate) fn later(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
    tag: &GString,
) -> Option<bool> {
    if !TRACKER.extends(tracker)
        || TRACKER.own(tracker) & 26 != 0
        || !tracker.get("_started").booleanize()
        || tracker.get("log_events").booleanize()
        || !value.is_finite()
    {
        return None;
    }
    let mut tally = obj(tracker, "_tally")?;
    let mut sim = native(&tally)?;
    let def = stat(&mut obj(tracker, "schema")?, stat_id)?;
    if !DEF.extends(&def)
        || DEF.own(&def) != 0
        || !def.get("derived").is_nil()
        || num(&def, "kind") != 0.
        || (num(&def, "max_rate") > 0. && tracker.get("clock").to::<Callable>().is_valid())
    {
        return None;
    }
    match num(&def, "value_type") as i64 {
        1 if value.fract() != 0. => return None,
        2 if value < 0. => return None,
        3 => return None,
        _ => {}
    }
    let row = element(&dict(tracker, "_players").get(id)?);
    let session = row.get("session")?.try_to::<Obj>().ok()?;
    let delta = row.get("delta")?.try_to::<Obj>().ok()?;
    if !VALUE.extends(&session)
        || VALUE.own(&session) != 0
        || !VALUE.extends(&delta)
        || VALUE.own(&delta) != 0
    {
        return None;
    }
    let (mut slot, mut kind) = handles(&tally, id, stat_id, tag);
    if kind < 0 {
        if num(&tally, "_kind_count") >= 4096. {
            return None;
        }
        kind = add_kind(
            &mut tally,
            &mut sim,
            def.clone(),
            stat_id,
            tag,
            cells(tracker, &def, dims),
        );
    }
    if slot < 0 {
        slot = sim.bind_mut().add_player();
        let mut slots = tally.get("_slots").to::<Dictionary<StringName, i64>>();
        slots.set(id, slot);
        let mut players = tally.get("_players").to::<Array<StringName>>();
        while players.len() <= slot as usize {
            players.push(&StringName::new());
        }
        players.set(slot as usize, id);
    }
    tally
        .get("_held")
        .to::<Dictionary<StringName, bool>>()
        .set(id, true);
    let mut why = sim.bind_mut().offer(slot, kind, value);
    if why == "ask" {
        let seen = starts(&tally, kind, &session);
        let owed = starts(&tally, kind, &delta);
        why = sim.bind_mut().offer_from(slot, kind, value, seen, owed);
    }
    if why == "held" {
        return Some(true);
    }
    tracker.emit_signal("refused", vslice![id, stat_id, GString::from(&why)]);
    Some(false)
}

#[godot_api(secondary)]
impl GSSimStatTally {
    #[func]
    fn announce_tracker(mut tracker: Obj) {
        announce(&mut tracker)
    }
    #[func]
    fn settle_tracker(mut tracker: Obj, id: StringName) {
        settle(&mut tracker, &id)
    }
    #[func]
    fn record_tracker(
        mut tracker: Obj,
        id: StringName,
        stat: StringName,
        value: f64,
        dims: VarDictionary,
    ) -> Variant {
        record(&mut tracker, &id, &stat, value, &dims).to_variant()
    }
    #[func]
    fn hold_tracker(
        mut tracker: Obj,
        id: StringName,
        stat: StringName,
        value: f64,
        dims: VarDictionary,
        tag: GString,
    ) -> Variant {
        later(&mut tracker, &id, &stat, value, &dims, &tag).to_variant()
    }
}
