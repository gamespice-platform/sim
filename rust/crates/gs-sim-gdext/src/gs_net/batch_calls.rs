//! What gs-net's `GSNetSnapshotBatch`, `GSNetBehaviourReceive` and `GSNetClock` scripts did around their native cores
//! for one snapshot, called by `receive.rs` without the scripts. The script objects keep every number.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{ProjectSettings, ResourceLoader};
use godot::prelude::*;
use std::cell::RefCell;

use crate::interp::GSSimInterpolator;
use crate::net_clock_frame;
use crate::snapshot::GSSimSnapshotCodec;
use crate::snapshot_batch::GSSimSnapshotBatch;

/// `GSNetRegistry.ID_BITS`.
const ID_BITS: i64 = 24;
/// `GSLog.Level.TRACE`, and the clock's channel.
const TRACE: i64 = 0;
const CLOCK_CHANNEL: &str = "net.clock";

thread_local! {
    static LOG: RefCell<Option<Gd<Object>>> = const { RefCell::new(None) };
}

fn int(object: &Gd<Object>, name: &str) -> i64 {
    object.get(name).try_to::<i64>().unwrap_or(0)
}

fn flag(object: &Gd<Object>, name: &str) -> bool {
    object.get(name).booleanize()
}

/// The two libraries behind a batch's script and its interpolator's.
fn natives(
    batch: &Gd<Object>,
    interpolator: &Gd<Object>,
) -> Option<(Gd<GSSimSnapshotBatch>, Gd<GSSimInterpolator>)> {
    Some((
        batch.get("_native").try_to().ok()?,
        interpolator.get("_native").try_to().ok()?,
    ))
}

/// Tells the batch of a config change at run time (a cvar).
fn match_batch(batch: &mut Gd<Object>, native: &Gd<GSSimSnapshotBatch>, config: &Gd<Object>) {
    let mut moved = |held: &str, asked: &str| {
        let on = flag(config, asked);
        let differs = on != flag(batch, held);
        if differs {
            batch.set(held, &on.to_variant());
        }
        differs.then_some(on)
    };
    if let Some(on) = moved("_skip", "skip_unchanged_state_applied") {
        native.bind().set_skip_unchanged_hooks(on);
    }
    if let Some(on) = moved("_mirrors_on", "state_mirrors") {
        native.bind().set_state_mirrors(on);
    }
    if let Some(on) = moved("_predicts_on", "reconcile_once_per_frame") {
        native.bind().set_apply_predicted(on);
    }
}

fn match_interpolator(interpolator: &Gd<Object>, config: &Gd<Object>) {
    interpolator.get("_config_glue").call(
        "match_config",
        &[interpolator.get("_native"), config.to_variant()],
    );
}

fn config_of(interpolator: &Gd<Object>) -> Option<Gd<Object>> {
    interpolator.get("config").try_to().ok()
}

/// Applies entities of `reader`'s snapshot until one is not the batch's. How many of `left` are still to read, the
/// reader at the first of them.
pub(super) fn apply(
    batch: &mut Gd<Object>,
    interpolator: &Gd<Object>,
    reader: &mut Gd<Object>,
    left: i64,
    tick: i64,
) -> i64 {
    batch.set("predicted_waiting", &false.to_variant());
    let (Some((native, interp)), Some(config)) =
        (natives(batch, interpolator), config_of(interpolator))
    else {
        return left;
    };
    match_batch(batch, &native, &config);
    match_interpolator(interpolator, &config);
    let Ok(bytes) = reader.get("_bytes").try_to::<PackedByteArray>() else {
        return left;
    };
    let args = [
        int(reader, "_bit_pos"),
        int(reader, "_end_bits"),
        left,
        ID_BITS,
        tick,
    ];
    let out = native
        .bind()
        .apply(bytes, PackedInt64Array::from(args.as_slice()), interp);
    let out = out.as_slice();
    if out.len() < 2 || out[1] >= left {
        return left;
    }
    reader.set("_bit_pos", &out[0].to_variant());
    let waiting = out.len() > 2 && out[2] > 0;
    batch.set("predicted_waiting", &waiting.to_variant());
    out[1]
}

/// Applies the unchanged list at `reader` to every entity held, the reader left after it. The ids not held; None, the
/// reader untouched, for a bad list.
pub(super) fn apply_tail(
    batch: &mut Gd<Object>,
    interpolator: &Gd<Object>,
    reader: &mut Gd<Object>,
    tick: i64,
    mark: i64,
    max_listed: i64,
) -> Option<Vec<i64>> {
    batch.set("predicted_waiting", &false.to_variant());
    let (native, interp) = natives(batch, interpolator)?;
    match_batch(batch, &native, &config_of(interpolator)?);
    let bytes = reader.get("_bytes").try_to::<PackedByteArray>().ok()?;
    let args = [
        int(reader, "_bit_pos"),
        int(reader, "_end_bits"),
        ID_BITS,
        tick,
        mark,
        max_listed,
    ];
    let out = native
        .bind()
        .apply_tail(bytes, PackedInt64Array::from(args.as_slice()), interp);
    let out = out.as_slice();
    if out.len() < 3 {
        return None;
    }
    reader.set("_bit_pos", &out[0].to_variant());
    batch.set("predicted_waiting", &(out[2] > 0).to_variant());
    Some(out[3..].to_vec())
}

/// The predicted entities applied since the last call: net id, the server's values, and so on.
pub(super) fn take_predicted(batch: &mut Gd<Object>) -> VarArray {
    batch.set("predicted_waiting", &false.to_variant());
    match batch.get("_native").try_to::<Gd<GSSimSnapshotBatch>>() {
        Ok(native) => native.bind().take_predicted(),
        Err(_) => VarArray::new(),
    }
}

/// Offers `identity` to the batch, whose script registers it; one it holds, or never can, is not offered again.
pub(super) fn hold(batch: &mut Gd<Object>, interpolator: &Gd<Object>, identity: &Gd<Object>) {
    let net_id = int(identity, "net_id");
    let never = batch
        .get("_never")
        .try_to::<AnyDictionary>()
        .is_ok_and(|never| never.contains_key(&net_id.to_variant()));
    let held = batch
        .get("_native")
        .try_to::<Gd<GSSimSnapshotBatch>>()
        .is_ok_and(|native| native.bind().has(net_id));
    if !never && !held {
        batch.call("hold", &[interpolator.to_variant(), identity.to_variant()]);
    }
}

/// `GSNetInterpolator.push`.
pub(super) fn push(interpolator: &Gd<Object>, net_id: i64, tick: i64, values: &VarDictionary) {
    let (Some(config), Ok(mut native)) = (
        config_of(interpolator),
        interpolator
            .get("_native")
            .try_to::<Gd<GSSimInterpolator>>(),
    ) else {
        return;
    };
    match_interpolator(interpolator, &config);
    native.bind_mut().push_values(net_id, tick, values);
}

pub(super) fn codec(behaviour: &Gd<Object>) -> Option<Gd<GSSimSnapshotCodec>> {
    behaviour.get("_sim_codec").try_to().ok()
}

/// `GSNetBehaviour.read_state`, or `apply_unchanged` without a reader. The failure code below 0, else 0 or more.
pub(super) fn read_state(
    behaviour: &Gd<Object>,
    reader: Option<&Gd<Object>>,
    tick: i64,
    rewind: bool,
) -> i64 {
    let Some(codec) = codec(behaviour) else {
        godot_error!("GSSimNetReceive: a behaviour was read before it was bound");
        return 0;
    };
    let codec = codec.bind();
    match reader {
        Some(reader) => codec.read_state(behaviour.clone(), reader.clone(), tick, rewind),
        None => {
            codec.read_nothing(behaviour.clone(), tick, rewind);
            0
        }
    }
}

/// `GSNetBehaviour._authoritative_into`: what the server last said, but for a value with a rate of its own that this
/// snapshot left out.
pub(super) fn authoritative_into(behaviour: &Gd<Object>, out: &mut VarDictionary) {
    let (Ok(baseline), Ok(read_now), Ok(declarations)) = (
        behaviour.get("_baseline").try_to::<AnyDictionary>(),
        behaviour.get("_read_now").try_to::<AnyDictionary>(),
        behaviour.get("net_vars").try_to::<AnyArray>(),
    ) else {
        return;
    };
    for declaration in declarations.iter_shared() {
        let Ok(declaration) = declaration.try_to::<Gd<Object>>() else {
            continue;
        };
        let property = declaration.get("property");
        let Some(value) = baseline.get(&property) else {
            continue;
        };
        let rate = declaration.get("max_rate").try_to::<f64>().unwrap_or(0.0);
        if rate > 0.0 && !read_now.contains_key(&property) {
            continue;
        }
        out.set(&property, &value);
    }
}

/// `GSNetClock.sync_from_server`.
pub(super) fn sync_clock(clock: &mut Gd<Object>, sampled: i64, rtt: f64) {
    let served = int(clock, "_servers_in_process") > 0;
    net_clock_frame::sync(clock, sampled, rtt, traced(), served);
}

/// `GSLog.enabled` for the clock's trace lines.
fn traced() -> bool {
    LOG.with(|log| {
        let mut log = log.borrow_mut();
        if log.is_none() {
            *log = log_script();
        }
        let Some(log) = log.as_ref() else {
            return false;
        };
        let level = log
            .get("_channel_levels")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|levels| levels.get(&CLOCK_CHANNEL.to_variant()))
            .unwrap_or_else(|| log.get("_level"));
        level.try_to::<i64>().unwrap_or(i64::MAX) <= TRACE
    })
}

fn log_script() -> Option<Gd<Object>> {
    let classes = ProjectSettings::singleton().get_global_class_list();
    let row = classes
        .iter_shared()
        .find(|row| row.get("class").is_some_and(|n| n.stringify() == "GSLog"))?;
    ResourceLoader::singleton()
        .load(&row.get("path")?.stringify())
        .map(|script| script.upcast::<Object>())
}
