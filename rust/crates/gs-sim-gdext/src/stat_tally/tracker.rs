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
/// Sorts of reading kept worked out; past it they start over.
const KINDS_KEPT: f64 = 4096.;
/// Bits: 1 `record`, 2 `record_later`, 4 `_settle`, 8 `apply_pending`.
static TRACKER: Stock = Stock::new(
    "gs_stats_tracker.gd",
    &["record", "record_later", "_settle", "apply_pending"],
);
static SCHEMA: Stock = Stock::new("gs_stats_schema.gd", &["find", "_reindex"]);
static DEF: Stock = Stock::new("gs_stats_def.gd", &["misfit", "merge"]);

fn dict(owner: &Obj, field: &str) -> AnyDictionary {
    owner
        .get(field)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}
pub(super) fn stat(schema: &mut Obj, id: &StringName) -> Option<Obj> {
    if !SCHEMA.extends(schema) || SCHEMA.own(schema) != 0 {
        return schema.call("find", vslice![*id]).try_to().ok();
    }
    reindex(schema)?.get(id)?.try_to().ok()
}
/// `GSStatsSchema._reindex`: the map by id, rebuilt when the number of defs changed.
pub(super) fn reindex(schema: &mut Obj) -> Option<VarDictionary> {
    let stats = schema.get("stats").try_to::<AnyArray>().ok()?;
    let mut index = schema.get("_by_id").to::<VarDictionary>();
    if num(schema, "_indexed_count") != stats.len() as f64 {
        index.clear();
        for def in stats.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
            index.set(&def.get("id"), &def.to_variant());
        }
        schema.set("_indexed_count", &(stats.len() as i64).to_variant());
    }
    Some(index)
}
pub(crate) fn declared(tracker: &Obj, id: &StringName) -> bool {
    obj(tracker, "schema").is_some_and(|mut schema| stat(&mut schema, id).is_some())
}

/// The sums of a tally: only `GSStatsTally.make()` builds one, so it is always the stock class.
fn native(tally: &Obj) -> Option<Gd<GSSimStatTally>> {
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
    for row in fresh.as_slice().as_chunks::<3>().0 {
        if let (Some(player), Some(name)) =
            (players.get(row[0] as usize), names.get(row[1] as usize))
        {
            signal.emit(vslice![player, StringName::from(&name), row[2]]);
        }
    }
}

pub(crate) fn announce(tracker: &mut Obj) {
    if !TRACKER.extends(tracker) || TRACKER.own(tracker) & 8 != 0 {
        tracker.call("apply_pending", &[]);
        return;
    }
    announce_now(tracker)
}

fn announce_now(tracker: &Obj) {
    let Some(tally) = obj(tracker, "_tally") else {
        return;
    };
    let Some(mut sim) = native(&tally) else {
        return;
    };
    let fresh = sim.bind_mut().fresh();
    emit(tracker, &tally, fresh);
}

pub(crate) fn settle(tracker: &mut Obj, id: &StringName) {
    if TRACKER.own(tracker) & 4 != 0 {
        tracker.call("_settle", vslice![*id]);
        return;
    }
    settle_now(tracker, id)
}

fn settle_now(tracker: &Obj, id: &StringName) {
    let Some(tally) = obj(tracker, "_tally") else {
        return;
    };
    let mut held = tally.get("_held").to::<Dictionary<StringName, bool>>();
    if !held.contains_key(id) {
        return;
    }
    let Some(mut sim) = native(&tally) else {
        return;
    };
    let Some(slot) = dict(&tally, "_slots")
        .get(id)
        .and_then(|v| v.try_to::<i64>().ok())
    else {
        return;
    };
    let Some((_, session, delta)) = sets(tracker, id) else {
        return;
    };
    held.remove(id);
    let (fresh, sums) = {
        let mut tally = sim.bind_mut();
        (tally.fresh_of(slot), tally.settle(slot))
    };
    let names = tally.get("_names").to::<PackedStringArray>();
    let cells = tally.get("_is_cell").to::<PackedByteArray>();
    for row in sums.as_slice().as_chunks::<3>().0 {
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

/// A player's row with its session and delta sets.
fn sets(tracker: &Obj, id: &StringName) -> Option<(VarDictionary, Obj, Obj)> {
    let row = element(&dict(tracker, "_players").get(id)?);
    let session = row.get("session")?.try_to::<Obj>().ok()?;
    let delta = row.get("delta")?.try_to::<Obj>().ok()?;
    Some((row, session, delta))
}

pub(crate) fn session(tracker: &mut Obj, id: &StringName) -> Option<Obj> {
    if !TRACKER.extends(tracker) || TRACKER.own(tracker) & 4 != 0 {
        return tracker.call("session_values", vslice![*id]).try_to().ok();
    }
    settle(tracker, id);
    dict(tracker, "_players")
        .get(id)
        .and_then(|row| element(&row).get("session"))
        .and_then(|v| v.try_to().ok())
}

pub(super) fn valid(value: &str) -> bool {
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

/// `GSStatsDef.merge`.
pub(super) fn join(def: &Obj, held: Option<f64>, value: f64) -> f64 {
    if DEF.own(def) & 2 != 0 {
        return float(&def.clone().call(
            "merge",
            vslice![held.unwrap_or_default(), value, held.is_some()],
        ));
    }
    held.map_or(value, |old| match num(def, "kind") as i64 {
        0 => old + value,
        2 => old.max(value),
        3 => old.min(value),
        _ => value,
    })
}

pub(super) fn merge(values: &Obj, key: &Variant, field: &str, def: &Obj, value: f64) -> f64 {
    let mut data = values.get(field).to::<VarDictionary>();
    let next = join(def, data.get(key).map(|v| float(&v)), value);
    data.set(key, &next.to_variant());
    next
}

/// `GSStatsDef.misfit`: why a reading does not fit its stat, empty when it does.
fn misfit(def: &Obj, held: Option<f64>, value: f64) -> String {
    if DEF.own(def) & 1 != 0 {
        return def
            .clone()
            .call(
                "misfit",
                vslice![held.unwrap_or_default(), value, held.is_some()],
            )
            .to_string();
    }
    let sort = num(def, "value_type") as i64;
    let next = join(def, held, value);
    let why = if sort == 1 && value.fract() != 0. {
        "not_integer"
    } else if sort == 3 && value != 0. && value != 1. {
        "not_bool"
    } else if sort == 2 && value < 0. {
        "negative_duration"
    } else if def.get("has_min").booleanize() && next < num(def, "min_value") {
        "below_min"
    } else if def.get("has_max").booleanize() && next > num(def, "max_value") {
        "above_max"
    } else {
        ""
    };
    why.to_owned()
}

/// A token bucket per player and stat: `max_rate` per minute, full at the start, refilled by time.
fn within_rate(tracker: &Obj, row: &VarDictionary, def: &Obj, value: f64) -> bool {
    let most = num(def, "max_rate");
    if most <= 0. || value <= 0. {
        return true;
    }
    let clock = tracker.get("clock").to::<Callable>();
    let now = if clock.is_valid() {
        float(&clock.call(&[]))
    } else {
        crate::stat_feed::now()
    };
    let mut buckets = row.get("rate").map(|v| element(&v)).unwrap_or_default();
    let id = def.get("id");
    let tokens = buckets.get(&id).map_or(most, |held| {
        let held = element(&held);
        let part = |name: &str| held.get(name).map_or(0., |v| float(&v));
        most.min(part("tokens") + (now - part("t")) * most / 60.)
    });
    let fits = value <= tokens;
    let mut left = VarDictionary::new();
    left.set("tokens", if fits { tokens - value } else { tokens });
    left.set("t", now);
    buckets.set(&id, &left.to_variant());
    fits
}

/// One append-only row of `drain_events`.
fn log(
    tracker: &mut Obj,
    row: &VarDictionary,
    id: &StringName,
    stat: &StringName,
    value: f64,
    dims: &VarDictionary,
) {
    let mut clean = VarDictionary::new();
    let context = crate::any_dict::read(dict(tracker, "_context"));
    for (axis, told) in context.iter_shared() {
        let (axis, told) = (axis.to_string(), told.to_string());
        if valid(&axis) && valid(&told) {
            clean.set(axis.as_str(), told.as_str());
        }
    }
    for (axis, told) in dims.iter_shared() {
        if !matches!(
            told.get_type(),
            VariantType::STRING | VariantType::STRING_NAME
        ) {
            continue;
        }
        let (axis, told) = (axis.to_string(), told.to_string());
        if valid(&axis) && valid(&told) {
            clean.set(axis.as_str(), told.as_str());
        } else {
            clean.remove(axis.as_str());
        }
    }
    let mut out = VarDictionary::new();
    out.set("session", &row.get("session_id").unwrap_or_default());
    out.set("player", &GString::from(id));
    out.set("stat", &GString::from(stat));
    out.set("dims", &clean);
    out.set("is_bot", &row.get("is_bot").unwrap_or_default());
    out.set("value", value);
    out.set(
        "t",
        godot::classes::Time::singleton().get_unix_time_from_system(),
    );
    let mut events = tracker.get("_events").to::<Array<VarDictionary>>();
    events.push(&out);
    // Late: a trim copies the whole log.
    let most = num(tracker, "max_events");
    if most > 0. && events.len() as f64 > most * 1.1 {
        let kept: Array<VarDictionary> = events
            .iter_shared()
            .skip(events.len() - most as usize)
            .collect();
        tracker.set("_events", &kept.to_variant());
    }
}

/// `GSStatsTracker.record` for callers in here: None when its script has to be asked, else the new total or why it was
/// refused (which `refused` has told already).
pub(crate) fn record(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
) -> Option<Result<f64, String>> {
    if !TRACKER.extends(tracker)
        || TRACKER.own(tracker) & 1 != 0
        || !tracker.get("_started").booleanize()
    {
        return None;
    }
    Some(file(tracker, id, stat_id, value, dims))
}

fn file(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
) -> Result<f64, String> {
    let said = apply(tracker, id, stat_id, value, dims);
    match &said {
        Ok(next) => tracker.emit_signal("recorded", vslice![*id, *stat_id, *next]),
        Err(why) => tracker.emit_signal("refused", vslice![*id, *stat_id, GString::from(why)]),
    };
    said
}

fn apply(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
) -> Result<f64, String> {
    // Readings of this stat held earlier go in first, so the sums run in the order they came.
    if let Some(tally) = obj(tracker, "_tally")
        && dict(&tally, "_held").contains_key(id)
        && let Some(sim) = native(&tally)
        && let Some(slot) = dict(&tally, "_slots").get(id)
    {
        let key = dict(&tally, "_keys")
            .get(&GString::from(stat_id))
            .map_or(-1, |v| v.to::<i64>());
        let held = sim.bind().holds(slot.to::<i64>(), key);
        if held {
            settle(tracker, id)
        }
    }
    let def = obj(tracker, "schema")
        .and_then(|mut schema| stat(&mut schema, stat_id))
        .ok_or("undeclared")?;
    if !def.get("derived").is_nil() {
        return Err("derived".into());
    }
    let (row, session, delta) = player(tracker, id).ok_or("invalid")?;
    if !value.is_finite() {
        return Err("invalid".into());
    }
    let held = dict(&session, "values").get(stat_id).map(|v| float(&v));
    let why = misfit(&def, held, value);
    if !why.is_empty() {
        return Err(why);
    }
    if !within_rate(tracker, &row, &def, value) {
        return Err("over_rate".into());
    }
    let keys = cells(tracker, &def, dims);
    let mut next = value;
    for (i, target) in [&session, &delta].into_iter().enumerate() {
        let total = merge(target, &stat_id.to_variant(), "values", &def, value);
        if i == 0 {
            next = total;
        }
        for key in keys.as_slice() {
            merge(target, &key.to_variant(), "cells", &def, value);
        }
    }
    if tracker.get("log_events").booleanize() {
        log(tracker, &row, id, stat_id, value, dims);
    }
    Ok(next)
}

/// [`sets`], after opening the row of a player nobody began.
fn player(tracker: &mut Obj, id: &StringName) -> Option<(VarDictionary, Obj, Obj)> {
    if !dict(tracker, "_players").contains_key(id) {
        tracker.call("begin", vslice![*id]);
    }
    sets(tracker, id)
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
    let kind_count = (num(tally, "_kind_count") as i64 + 1).to_variant();
    tally.set("_kind_count", &kind_count);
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

/// `GSStatsTracker.record_later` for callers in here: None when its script has to be asked.
pub(crate) fn later(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
    tag: &GString,
) -> Option<bool> {
    if !TRACKER.extends(tracker)
        || TRACKER.own(tracker) & 2 != 0
        || !tracker.get("_started").booleanize()
    {
        return None;
    }
    Some(hold(tracker, id, stat_id, value, dims, tag))
}

/// A counter's reading of the right type, and none that needs the game's clock.
fn holdable(tracker: &Obj, def: &Obj, value: f64) -> bool {
    let fits = match num(def, "value_type") as i64 {
        1 => value.fract() == 0.,
        2 => value >= 0.,
        3 => false,
        _ => true,
    };
    fits && value.is_finite()
        && DEF.own(def) == 0
        && !tracker.get("log_events").booleanize()
        && def.get("derived").is_nil()
        && num(def, "kind") == 0.
        && !(num(def, "max_rate") > 0. && tracker.get("clock").to::<Callable>().is_valid())
}

fn hold(
    tracker: &mut Obj,
    id: &StringName,
    stat_id: &StringName,
    value: f64,
    dims: &VarDictionary,
    tag: &GString,
) -> bool {
    let def = obj(tracker, "schema")
        .and_then(|mut schema| stat(&mut schema, stat_id))
        .filter(|def| holdable(tracker, def, value));
    let sums = obj(tracker, "_tally").and_then(|tally| native(&tally).map(|sim| (tally, sim)));
    let (Some(def), Some((mut tally, mut sim))) = (def, sums) else {
        return match record(tracker, id, stat_id, value, dims) {
            Some(said) => said.is_ok(),
            None => tracker
                .call("record", vslice![*id, *stat_id, value, *dims])
                .try_to::<Obj>()
                .is_ok_and(|said| said.get("ok").booleanize()),
        };
    };
    let Some((_, session, delta)) = player(tracker, id) else {
        return false;
    };
    let (_, mut kind) = handles(&tally, id, stat_id, tag);
    if kind < 0 {
        if num(&tally, "_kind_count") >= KINDS_KEPT {
            tracker.call("_restart_tally", &[]);
            let fresh = obj(tracker, "_tally").and_then(|t| native(&t).map(|sim| (t, sim)));
            let Some(fresh) = fresh else {
                return false;
            };
            (tally, sim) = fresh;
        }
        let keys = cells(tracker, &def, dims);
        kind = add_kind(&mut tally, &mut sim, def, stat_id, tag, keys);
    }
    let (mut slot, _) = handles(&tally, id, stat_id, tag);
    if slot < 0 {
        slot = sim.bind_mut().add_player();
        let mut slots = tally.get("_slots").to::<Dictionary<StringName, i64>>();
        slots.set(id, slot);
        let mut players = tally.get("_players").to::<Array<StringName>>();
        while players.len() <= slot as usize {
            players.push(&StringName::default());
        }
        players.set(slot as usize, id);
    }
    tally
        .get("_held")
        .to::<Dictionary<StringName, bool>>()
        .set(id, true);
    let held = StringName::from("held");
    let mut why = sim.bind_mut().offer(slot, kind, value);
    if why == "ask" {
        let seen = starts(&tally, kind, &session);
        let owed = starts(&tally, kind, &delta);
        why = sim.bind_mut().offer_from(slot, kind, value, seen, owed);
    }
    if why == held {
        return true;
    }
    tracker.emit_signal("refused", vslice![*id, *stat_id, GString::from(&why)]);
    false
}

/// What `GSStatsTracker`'s own methods run on; an override that calls `super` lands here once.
#[godot_api(secondary)]
impl GSSimStatTally {
    #[func]
    fn announce_tracker(tracker: Obj) {
        crate::calls::hit("GSSimStatTally.announce_tracker");
        announce_now(&tracker)
    }
    #[func]
    fn settle_tracker(tracker: Obj, id: StringName) {
        crate::calls::hit("GSSimStatTally.settle_tracker");
        settle_now(&tracker, &id)
    }
    /// The new session total, or why the reading was refused.
    #[func]
    fn record_tracker(
        mut tracker: Obj,
        id: StringName,
        stat: StringName,
        value: f64,
        dims: AnyDictionary,
    ) -> Variant {
        crate::calls::hit("GSSimStatTally.record_tracker");
        match file(
            &mut tracker,
            &id,
            &stat,
            value,
            &crate::any_dict::read(dims),
        ) {
            Ok(total) => total.to_variant(),
            Err(why) => why.to_variant(),
        }
    }
    #[func]
    fn hold_tracker(
        mut tracker: Obj,
        id: StringName,
        stat: StringName,
        value: f64,
        dims: AnyDictionary,
        tag: GString,
    ) -> bool {
        crate::calls::hit("GSSimStatTally.hold_tracker");
        let dims = crate::any_dict::read(dims);
        hold(&mut tracker, &id, &stat, value, &dims, &tag)
    }
}
