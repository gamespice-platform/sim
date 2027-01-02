//! What gs-net's `GSNetSnapshotBatch`, `GSNetBehaviourReceive` and `GSNetClock` scripts did around their native cores
//! for one snapshot, called by `receive.rs` without the scripts. The script objects keep every number.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{ProjectSettings, ResourceLoader};
use godot::prelude::*;
use std::cell::RefCell;

use crate::interp::GSSimInterpolator;
use crate::net_clock_frame;
use crate::net_glue::GSSimNetGlue;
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
    object.get(name).try_to_relaxed::<i64>().unwrap_or(0)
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

pub(crate) fn match_interpolator(interpolator: &Gd<Object>, config: &Gd<Object>) {
    let Ok(mut glue) = interpolator
        .get("_config_glue")
        .try_to::<Gd<GSSimNetGlue>>()
    else {
        return;
    };
    glue.bind_mut()
        .match_config(interpolator.get("_native"), config.clone());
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

/// Register an entity once its first snapshot has supplied a track or an authoritative baseline.
pub(super) fn hold(batch: &mut Gd<Object>, interpolator: &Gd<Object>, identity: &Gd<Object>) {
    use crate::stock::Stock;
    static BATCH: Stock = Stock::new("gs_net_snapshot_batch.gd", &["hold"]);
    if BATCH.own(batch) != 0 {
        batch.call("hold", &[interpolator.to_variant(), identity.to_variant()]);
        return;
    }
    hold_stock(batch, interpolator, identity);
}

fn hold_stock(batch: &mut Gd<Object>, interpolator: &Gd<Object>, identity: &Gd<Object>) {
    let net_id = int(identity, "net_id");
    let Ok(never) = batch.get("_never").try_to::<VarDictionary>() else {
        return;
    };
    let Some((native, interp)) = natives(batch, interpolator) else {
        return;
    };
    if never.contains_key(net_id) || native.bind().has(net_id) {
        return;
    }
    let predicted = flag(identity, "predicted");
    if predicted {
        if !config_of(interpolator).is_some_and(|c| flag(&c, "reconcile_once_per_frame")) {
            return;
        }
    } else if interp.bind().newest(net_id) < 0 {
        return;
    }
    let Ok(behaviours) = identity.get("behaviours").try_to::<AnyArray>() else {
        return;
    };
    let mut parts = VarArray::new();
    let mut never = never;
    for entry in behaviours.iter_shared() {
        let Ok(mut behaviour) = entry.try_to::<Gd<Object>>() else {
            return;
        };
        if !flag(&behaviour, "_registered") {
            return;
        }
        let Some(codec) = codec(&behaviour) else {
            return;
        };
        let (reads, writes, listen) = codec.bind().hooks();
        if !flag(&behaviour, "batch_writes") || predicted && !(reads && writes) {
            never.set(net_id, true);
            return;
        }
        let Ok(vars) = behaviour.get("net_vars").try_to::<AnyArray>() else {
            return;
        };
        let mut names = VarArray::new();
        let mut flags = PackedByteArray::new();
        let mut rules = PackedByteArray::new();
        for (i, var) in vars.iter_shared().enumerate() {
            let Ok(var) = var.try_to::<Gd<Object>>() else {
                return;
            };
            let custom = var
                .get("change_handler")
                .try_to::<Callable>()
                .is_ok_and(|h| h.is_valid());
            if custom || !codec.bind().decls().get(i).is_some_and(|d| d.native) {
                never.set(net_id, true);
                return;
            }
            names.push(&var.get("property"));
            flags.push(u8::from(flag(&var, "interpolate")));
            if predicted {
                let rated = var.get("max_rate").to::<f64>() > 0.0;
                rules.push(u8::from(flag(&var, "client_predicts")) + 2 * u8::from(rated));
            }
        }
        let mut row = varray![
            &behaviour.clone(),
            &codec,
            &names,
            &flags,
            listen,
            &behaviour.get("state_applied_every_snapshot")
        ];
        let groups = behaviour.get("state_groups").to::<PackedByteArray>();
        if predicted || !groups.is_empty() {
            row.push(&groups.to_variant());
        }
        if predicted {
            row.push(&rules.to_variant());
        }
        behaviour.set("_changed_groups", &(-1i64).to_variant());
        parts.push(&row.to_variant());
    }
    let held = if predicted {
        native
            .bind()
            .register_predicted(net_id, parts.upcast_any_array())
    } else {
        native
            .bind()
            .register(net_id, parts.upcast_any_array(), None)
    };
    if !held {
        never.set(net_id, true);
        return;
    }
    let changed = Callable::from_object_method(batch, "_on_owner_changed").bind(vslice![net_id]);
    let mut identity = identity.clone();
    if !identity.is_connected("owner_changed", &changed) {
        identity.connect("owner_changed", &changed);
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

pub(crate) fn codec(behaviour: &Gd<Object>) -> Option<Gd<GSSimSnapshotCodec>> {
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
        let rate = declaration
            .get("max_rate")
            .try_to_relaxed::<f64>()
            .unwrap_or(0.0);
        if rate > 0.0 && !read_now.contains_key(&property) {
            continue;
        }
        out.set(&property, &value);
    }
}

/// `GSNetClock.sync_from_server`.
pub(super) fn sync_clock(clock: &mut Gd<Object>, sampled: i64, rtt: f64) {
    let served = net_clock_frame::served(clock);
    net_clock_frame::sync(clock, sampled, rtt, traced(), served);
}

/// `GSLog.enabled` for the clock's trace lines.
pub(crate) fn traced() -> bool {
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
        level.try_to_relaxed::<i64>().unwrap_or(i64::MAX) <= TRACE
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

#[godot_api(secondary)]
impl GSSimSnapshotBatch {
    #[func]
    fn offer_entity(&self, mut batch: Gd<Object>, interpolator: Gd<Object>, identity: Gd<Object>) {
        hold_stock(&mut batch, &interpolator, &identity);
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetSnapshotBatchHost {}

fn batch_core(batch: &Gd<Object>) -> Option<Gd<GSSimSnapshotBatch>> {
    batch.get("_native").try_to().ok()
}

pub(crate) fn forget(batch: &Gd<Object>, id: i64) {
    if let Some(native) = batch_core(batch) {
        native.bind().forget(id);
    }
    batch.get("_never").call("erase", &[id.to_variant()]);
}

#[godot_api]
impl GSSimNetSnapshotBatchHost {
    #[func(gd_self)]
    fn hold(this: Gd<Self>, interpolator: Gd<Object>, identity: Gd<Object>) {
        hold_stock(&mut this.upcast(), &interpolator, &identity);
    }
    #[func(gd_self)]
    fn last_changed(this: Gd<Self>) -> PackedInt64Array {
        batch_core(&this.upcast())
            .map(|n| n.bind().last_changed())
            .unwrap_or_default()
    }
    #[func(gd_self)]
    fn hooks_skipped(this: Gd<Self>) -> i64 {
        batch_core(&this.upcast()).map_or(0, |n| n.bind().hooks_skipped())
    }
    #[func(gd_self)]
    fn hooks_mirrored(this: Gd<Self>) -> i64 {
        batch_core(&this.upcast()).map_or(0, |n| n.bind().hooks_mirrored())
    }
    #[func(gd_self)]
    fn size(this: Gd<Self>) -> i64 {
        batch_core(&this.upcast()).map_or(0, |n| n.bind().size())
    }
    #[func(gd_self)]
    fn has(this: Gd<Self>, net_id: i64) -> bool {
        batch_core(&this.upcast()).is_some_and(|n| n.bind().has(net_id))
    }
    #[func(gd_self)]
    fn bind_state_mirror(
        this: Gd<Self>,
        behaviour: Gd<Object>,
        state: Gd<Object>,
        node: Gd<godot::classes::Node3D>,
        tick_prop: StringName,
        guards: AnyArray,
        timer_scale: f64,
    ) -> bool {
        let Some(identity) = crate::game_frame::obj(&behaviour, "identity") else {
            return false;
        };
        batch_core(&this.upcast()).is_some_and(|n| {
            n.bind().bind_state_mirror(
                int(&identity, "net_id"),
                behaviour,
                state,
                node,
                tick_prop,
                guards,
                timer_scale,
            )
        })
    }
    #[func(gd_self)]
    fn bind_state_copies(this: Gd<Self>, behaviour: Gd<Object>, rows: AnyArray) -> bool {
        let Some(identity) = crate::game_frame::obj(&behaviour, "identity") else {
            return false;
        };
        batch_core(&this.upcast()).is_some_and(|n| {
            n.bind()
                .bind_state_copies(int(&identity, "net_id"), behaviour, rows)
        })
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, net_id: i64) {
        forget(&this.upcast(), net_id);
    }
    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        let batch = this.upcast::<Object>();
        if let Some(native) = batch_core(&batch) {
            native.bind().clear();
        }
        batch.get("_never").call("clear", &[]);
    }
    #[func(gd_self)]
    fn _on_owner_changed(this: Gd<Self>, _old: i64, _new: i64, net_id: i64) {
        forget(&this.upcast(), net_id);
    }
}
