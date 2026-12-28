//! What gs-replay's taps do for every game event and every payload sent: `GSSimReplayEventTap` and
//! `GSSimReplayNetTap`. Each reads its script tap's settings as they are now and writes into the recorder's log;
//! the recorder's script hears only of a sealed chunk or a refused record.

use super::log::{GSSimReplayLog, holds_object};
use crate::names::{held, names, read, write};
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary, vdict};
use godot::prelude::*;

names!(Keys {
    recorder,
    recording = "_recording",
    log = "_log",
    chunk_ticks,
    chunk_bytes,
    max_record_bytes,
    compression,
    taken = "_taken",
    failed = "_failed",
    error,
    recorded = "_recorded",
    bytes = "_bytes",
    ok,
    channel,
    tick_fn,
    tick,
    clock,
    manager = "_manager",
    original = "_original",
    peer_id,
    names,
    include_cancelled,
    name,
    data,
    cancelled,
    cancel_reason,
    describe,
});

impl Keys {
    /// The tap's recorder while it records.
    fn recorder(&self, tap: &Gd<Object>) -> Option<Gd<Object>> {
        held::<Object>(tap, &self.recorder).filter(|r| read(r, &self.recording))
    }

    /// `tick_fn`'s answer, when the tap has one.
    fn asked_tick(&self, tap: &Gd<Object>) -> Option<i64> {
        let ask = read_callable(tap, &self.tick_fn)?;
        Some(whole(&ask.call(&[])))
    }

    /// One record of plain data. When it was refused, counts that on the tap and answers why.
    fn record(
        &self,
        tap: &mut Gd<Object>,
        mut to: Gd<Object>,
        tick: i64,
        value: &Variant,
    ) -> Result<(), Option<GString>> {
        let channel: StringName = read(tap, &self.channel);
        let limits = Vector3i::new(
            read::<i64>(&to, &self.chunk_ticks) as i32,
            read::<i64>(&to, &self.chunk_bytes) as i32,
            read::<i64>(&to, &self.max_record_bytes) as i32,
        );
        let compression = read(&to, &self.compression);
        let Some(mut log) = held::<GSSimReplayLog>(&to, &self.log) else {
            return Err(None);
        };
        let status = log
            .bind_mut()
            .put_value(tick, channel.clone(), value, limits, compression);
        if status == 0 {
            return Ok(());
        }
        let result = to.call(
            &self.taken,
            &[status.to_variant(), tick.to_variant(), channel.to_variant()],
        );
        let Ok(result) = result.try_to::<Gd<Object>>() else {
            return Err(None);
        };
        if read::<bool>(&result, &self.ok) {
            return Ok(());
        }
        self.add(tap, &self.failed, 1);
        Err(Some(GString::from(&result.get(&self.error).stringify())))
    }

    fn add(&self, tap: &mut Gd<Object>, name: &StringName, more: i64) {
        let now = read::<i64>(tap, name);
        write(tap, name, now + more);
    }
}

/// `GSLog.debug`, about a record the recorder turned down.
fn tell(log: &Option<Callable>, message: &str, fields: &VarDictionary) {
    if let Some(log) = log {
        log.call(&[
            StringName::from("replay").to_variant(),
            message.to_variant(),
            fields.to_variant(),
        ]);
    }
}

fn read_callable(of: &Gd<Object>, name: &StringName) -> Option<Callable> {
    of.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// What the script's `int()` makes of a tick.
fn whole(value: &Variant) -> i64 {
    value
        .try_to::<i64>()
        .or_else(|_| value.try_to::<f64>().map(|v| v as i64))
        .unwrap_or_default()
}

fn tap_of(id: i64) -> Option<Gd<Object>> {
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

/// `value` with an object as its `describe()` (one level), and callables, signals and RIDs as null.
/// Depth-bounded.
fn plain(k: &Keys, value: &Variant, depth: u32) -> Variant {
    if depth > 16 {
        return Variant::nil();
    }
    match value.get_type() {
        VariantType::OBJECT => match value.try_to::<Gd<Object>>() {
            Ok(mut object) if depth < 2 && object.has_method(&k.describe) => {
                let told = object.call(&k.describe, &[]);
                plain(k, &told, depth + 1)
            }
            _ => Variant::nil(),
        },
        VariantType::CALLABLE | VariantType::SIGNAL | VariantType::RID => Variant::nil(),
        VariantType::ARRAY => {
            let mut out = VarArray::new();
            if let Ok(from) = value.try_to::<AnyArray>() {
                for item in from.iter_shared() {
                    out.push(&plain(k, &item, depth + 1));
                }
            }
            out.to_variant()
        }
        VariantType::DICTIONARY => {
            let mut out = VarDictionary::new();
            if let Ok(from) = value.try_to::<AnyDictionary>() {
                for (key, item) in from.iter_shared() {
                    if !holds_object(&key, 0) {
                        out.set(&key, &plain(k, &item, depth + 1));
                    }
                }
            }
            out.to_variant()
        }
        _ => value.clone(),
    }
}

/// Records each event a `GSReplayEventTap`'s bus fires.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReplayEventTap {
    k: Keys,
    tap: i64,
    log: Option<Callable>,
}

#[godot_api]
impl GSSimReplayEventTap {
    /// The script tap whose settings and counters these are; not kept alive from here.
    #[func]
    fn serve(&mut self, tap: Gd<Object>) {
        self.tap = tap.instance_id().to_i64();
    }

    /// Where a record the recorder turned down is told: `GSLog.debug`.
    #[func]
    fn tell_through(&mut self, log: Callable) {
        self.log = Some(log);
    }

    /// The bus's `event_fired`. Nothing is borrowed for writing: a `describe` or a sealed chunk may fire another.
    #[func(gd_self)]
    fn event(this: Gd<Self>, event: Option<Gd<Object>>) {
        crate::calls::hit("GSSimReplayEventTap.event");
        let me = this.bind();
        let k = &me.k;
        let (Some(event), Some(mut tap)) = (event, tap_of(me.tap)) else {
            return;
        };
        let Some(recorder) = k.recorder(&tap) else {
            return;
        };
        let name = event.get(&k.name).stringify();
        let only: PackedStringArray = read(&tap, &k.names);
        if !only.is_empty() && !only.contains(&name) {
            return;
        }
        let cancelled = event.get(&k.cancelled).booleanize();
        if cancelled && !read::<bool>(&tap, &k.include_cancelled) {
            return;
        }
        let mut entry = vdict! { "name" => &name, "data" => &plain(k, &event.get(&k.data), 0) };
        if cancelled {
            entry.set("cancelled", true);
            entry.set("cancel_reason", &event.get(&k.cancel_reason).stringify());
        }
        let tick = k.asked_tick(&tap).unwrap_or_default();
        match k.record(&mut tap, recorder, tick, &entry.to_variant()) {
            Ok(()) => k.add(&mut tap, &k.recorded, 1),
            Err(Some(why)) => tell(
                &me.log,
                "event not recorded",
                &vdict! { "event" => &name, "why" => &why },
            ),
            Err(None) => {}
        }
    }
}

/// Records the payloads that go through a `GSReplayNetTap`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReplayNetTap {
    k: Keys,
    tap: i64,
    log: Option<Callable>,
}

#[godot_api]
impl GSSimReplayNetTap {
    /// The script tap whose settings and counters these are; not kept alive from here.
    #[func]
    fn serve(&mut self, tap: Gd<Object>) {
        self.tap = tap.instance_id().to_i64();
    }

    /// Where a record the recorder turned down is told: `GSLog.debug`.
    #[func]
    fn tell_through(&mut self, log: Callable) {
        self.log = Some(log);
    }

    /// The manager's `send_fn`: sends as before, then records what the tap's peer gets (0 reaches every peer).
    #[func(gd_self)]
    fn send(this: Gd<Self>, to_peer: i64, payload: PackedByteArray, delivery: i64) {
        crate::calls::hit("GSSimReplayNetTap.send");
        let me = this.bind();
        let k = &me.k;
        let Some(mut tap) = tap_of(me.tap) else {
            return;
        };
        if let Some(original) = read_callable(&tap, &k.original) {
            original.call(&[
                to_peer.to_variant(),
                payload.to_variant(),
                delivery.to_variant(),
            ]);
        }
        let Some(recorder) = k.recorder(&tap) else {
            return;
        };
        let peer = read::<i64>(&tap, &k.peer_id);
        if peer >= 0 && to_peer != peer && to_peer != 0 {
            return;
        }
        let tick = k.asked_tick(&tap).unwrap_or_else(|| {
            held::<Object>(&tap, &k.manager)
                .and_then(|manager| held::<Object>(&manager, &k.clock))
                .map_or(0, |clock| whole(&clock.get(&k.tick)))
        });
        let size = payload.len() as i64;
        let entry = vdict! { "peer" => to_peer, "delivery" => delivery, "payload" => &payload };
        match k.record(&mut tap, recorder, tick, &entry.to_variant()) {
            Ok(()) => {
                k.add(&mut tap, &k.recorded, 1);
                k.add(&mut tap, &k.bytes, size);
            }
            Err(Some(why)) => tell(
                &me.log,
                "net payload not recorded",
                &vdict! { "why" => &why },
            ),
            Err(None) => {}
        }
    }
}
