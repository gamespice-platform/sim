//! `GSSimNetReceive`: the client's side of a snapshot (admit, entity walk, unchanged tail, part trailer, flush pacing)
//! and the server's side of an ack. Holds nothing: the manager keeps the state, and a behaviour's own `read_state`,
//! `apply_unchanged`, `_net_read_property`, `_net_write_property` and `_authoritative_into` run as they did.
//!
//! A failure is returned as `[version mismatch, message, detail]` for the manager to make its `GSResult` from.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_snapshot::Reader;

use crate::net_say;
use crate::net_tables::identity as identity_of;

use super::server_roster::{queue_one, reconcile_one};

// As the manager's constants of the same names.
const SEEN_TICKS_KEPT: usize = 16;
const UNCHANGED_TAIL_MARK: i64 = 0x0F;
const MAX_UNCHANGED_LISTED: i64 = 1 << 16;

fn object(value: &Variant) -> Option<Gd<Object>> {
    value.try_to::<Gd<Object>>().ok()
}

fn int(object: &Gd<Object>, name: &str) -> i64 {
    object.get(name).try_to::<i64>().unwrap_or(0)
}

fn flag(object: &Gd<Object>, name: &str) -> bool {
    object.get(name).booleanize()
}

fn member(object_: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    object(&object_.get(name))
}

fn put(target: &mut Gd<Object>, name: &str, value: i64) {
    target.set(name, &value.to_variant());
}

fn array(value: Variant) -> Option<AnyArray> {
    value.try_to::<AnyArray>().ok()
}

fn failure(version: bool, message: &str, detail: String) -> Variant {
    let mut out = VarArray::new();
    out.push(&version.to_variant());
    out.push(&message.to_variant());
    out.push(&GString::from(detail.as_str()).to_variant());
    out.to_variant()
}

fn parse(message: &str) -> Variant {
    failure(false, message, String::new())
}

/// `count` fields read from where the script `reader` stands, which is left past them. None once it is exhausted.
fn read<const N: usize>(reader: &mut Gd<Object>, widths: [i64; N]) -> Option<[i64; N]> {
    if flag(reader, "exhausted") {
        return None;
    }
    let bytes = reader.get("_bytes").try_to::<PackedByteArray>().ok()?;
    let mut cursor = Reader::at(
        bytes.as_slice(),
        int(reader, "_bit_pos"),
        int(reader, "_end_bits"),
    );
    let mut out = [0; N];
    for (slot, bits) in out.iter_mut().zip(widths) {
        *slot = cursor.read_bits(bits);
    }
    let (pos, exhausted) = (cursor.bit_pos, cursor.exhausted);
    put(reader, "_bit_pos", pos);
    if exhausted {
        reader.set("exhausted", &true.to_variant());
        return None;
    }
    Some(out)
}

fn remaining(reader: &Gd<Object>) -> i64 {
    let size = reader
        .get("_bytes")
        .try_to::<PackedByteArray>()
        .map_or(0, |bytes| bytes.len() as i64);
    let end = int(reader, "_end_bits");
    let end = if end < 0 { size << 3 } else { end };
    (end - int(reader, "_bit_pos")).max(0)
}

fn signed(raw: i64, bits: i64) -> i64 {
    if raw & (1 << (bits - 1)) != 0 {
        raw - (1 << bits)
    } else {
        raw
    }
}

/// The result of a behaviour's read, when it failed.
fn failed_read(result: &Variant) -> bool {
    object(result).is_some_and(|result| !flag(&result, "ok"))
}

/// One entity of a snapshot. Null when applied, else the behaviour's failed `GSResult` or a failure.
fn apply_one(
    manager: &mut Gd<Object>,
    identity: &Gd<Object>,
    tick: i64,
    mut reader: Option<&mut Gd<Object>>,
    behaviour_count: i64,
) -> Variant {
    let Some(behaviours) = array(identity.get("behaviours")) else {
        return Variant::nil();
    };
    let predicted = flag(identity, "predicted");
    let once = member(manager, "config").is_some_and(|c| flag(&c, "reconcile_once_per_frame"));
    let mut values = VarDictionary::new();
    for b in 0..behaviour_count.max(0) as usize {
        if b >= behaviours.len() {
            return failure(
                true,
                "Behaviour count mismatch.",
                format!(
                    "entity {}: sent {}, local has {}",
                    int(identity, "net_id"),
                    behaviour_count,
                    behaviours.len()
                ),
            );
        }
        let Some(mut behaviour) = object(&behaviours.at(b)) else {
            continue;
        };
        if predicted {
            // Deferred, the prediction stays in the properties until the flush.
            let mut held: Vec<(Variant, Variant)> = Vec::new();
            if once && let Some(declarations) = array(behaviour.get("net_vars")) {
                for declaration in declarations.iter_shared() {
                    let Some(declaration) = object(&declaration) else {
                        continue;
                    };
                    if flag(&declaration, "client_predicts") {
                        let property = declaration.get("property");
                        let now =
                            behaviour.call("_net_read_property", std::slice::from_ref(&property));
                        held.push((property, now));
                    }
                }
            }
            match reader.as_deref_mut() {
                None => {
                    behaviour.call("apply_unchanged", &[tick.to_variant(), true.to_variant()]);
                }
                Some(reader) => {
                    let applied = behaviour.call(
                        "read_state",
                        &[reader.to_variant(), tick.to_variant(), true.to_variant()],
                    );
                    if failed_read(&applied) {
                        return applied;
                    }
                }
            }
            behaviour.call("_authoritative_into", &[values.to_variant()]);
            for (property, value) in held {
                behaviour.call("_net_write_property", &[property, value]);
            }
        } else {
            match reader.as_deref_mut() {
                None => {
                    behaviour.call("apply_unchanged", &[tick.to_variant()]);
                }
                Some(reader) => {
                    let applied =
                        behaviour.call("read_state", &[reader.to_variant(), tick.to_variant()]);
                    if failed_read(&applied) {
                        return applied;
                    }
                }
            }
            // What the server last sent, not what the property holds: an interpolated property holds the blend.
            let (Ok(baseline), Some(declarations)) = (
                behaviour.get("_baseline").try_to::<AnyDictionary>(),
                array(behaviour.get("net_vars")),
            ) else {
                continue;
            };
            for declaration in declarations.iter_shared() {
                let Some(declaration) = object(&declaration) else {
                    continue;
                };
                if flag(&declaration, "interpolate") {
                    let property = declaration.get("property");
                    if let Some(value) = baseline.get(&property) {
                        values.set(&property, &value);
                    }
                }
            }
        }
    }
    if predicted {
        if once {
            queue_one(manager, identity, tick, &values.to_variant());
        } else {
            reconcile_one(
                manager,
                &identity.to_variant(),
                &tick.to_variant(),
                &values.to_variant(),
            );
        }
    } else if !values.is_empty()
        && let Some(mut interpolator) = member(manager, "interpolator")
    {
        interpolator.call(
            "push",
            &[
                identity.get("net_id"),
                tick.to_variant(),
                values.to_variant(),
            ],
        );
    }
    Variant::nil()
}

fn queue_predicted(manager: &mut Gd<Object>, batch: &mut Gd<Object>, tick: i64) {
    let Some(rows) = array(batch.call("take_predicted", &[])) else {
        return;
    };
    let Some(mut registry) = member(manager, "registry") else {
        return;
    };
    for index in (1..rows.len()).step_by(2) {
        let held = identity_of(&mut registry, &rows.at(index - 1));
        if let Some(identity) = object(&held) {
            queue_one(manager, &identity, tick, &rows.at(index));
        }
    }
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimNetReceive {}

#[godot_api]
impl GSSimNetReceive {
    /// Null to read on, else the applied tick to answer with (superseded or repeated).
    #[func]
    fn admit(&self, mut manager: Gd<Object>, tick: i64) -> Variant {
        crate::calls::hit("GSSimNetReceive.admit");
        let (Some(mut stats), Some(config)) =
            (member(&manager, "stats"), member(&manager, "config"))
        else {
            return Variant::nil();
        };
        // Every time: a client adopts the server's tick rate after it started.
        let interval = crate::net_tables::ticks_per_snapshot(&config).to_variant();
        stats.set("snapshot_interval_ticks", &interval);
        // Once per tick, not per part.
        if let Ok(mut seen) = manager.get("_seen_ticks").try_to::<Array<i64>>()
            && !seen.contains(tick)
        {
            seen.push(tick);
            if seen.len() > SEEN_TICKS_KEPT {
                seen.pop_front();
            }
            net_say::note_snapshot(&mut stats, tick);
        }
        let receiving = int(&manager, "_receiving_tick");
        let applied = int(&manager, "_applied_snapshot_tick");
        // Superseded (applying it would overwrite newer state), or every part is in: a repeat.
        if tick < receiving || (tick == receiving && applied == tick) {
            return applied.to_variant();
        }
        if tick > receiving {
            put(&mut manager, "_receiving_tick", tick);
            put(&mut manager, "_receiving_mask", 0);
            put(&mut manager, "_receiving_total", 0);
            // The first part to arrive is the snapshot's arrival, for timing.
            if let (Some(mut interpolator), Some(mut clock)) =
                (member(&manager, "interpolator"), member(&manager, "clock"))
            {
                net_say::note_timing(&mut interpolator, "note_arrival", &[]);
                let rtt = net_say::rtt_percentile(&stats, 0.5).to_variant();
                clock.call("sync_from_server", &[tick.to_variant(), rtt]);
                let late = [
                    tick.to_variant(),
                    net_say::received_tick(&clock).to_variant(),
                ];
                net_say::note_timing(&mut interpolator, "note_lateness", &late);
            }
        }
        Variant::nil()
    }

    /// The snapshot's entries. Null when all were applied, true to stop at an unknown entity, else a failure or a
    /// behaviour's failed `GSResult`. `id_bits` is the registry's.
    #[func]
    fn entities(
        &self,
        mut manager: Gd<Object>,
        mut reader: Gd<Object>,
        count: i64,
        tick: i64,
        id_bits: i64,
    ) -> Variant {
        crate::calls::hit("GSSimNetReceive.entities");
        let (Some(mut interpolator), Some(mut registry)) = (
            member(&manager, "interpolator"),
            member(&manager, "registry"),
        ) else {
            return Variant::nil();
        };
        let Some(mut batch) = member(&interpolator, "snapshot_batch") else {
            return Variant::nil();
        };
        let mut left = count;
        while left > 0 {
            // The native batch takes every entity it holds; one it does not is read here.
            if !flag(&reader, "exhausted") {
                left = batch
                    .call(
                        "apply",
                        &[
                            interpolator.to_variant(),
                            reader.to_variant(),
                            left.to_variant(),
                            tick.to_variant(),
                        ],
                    )
                    .try_to::<i64>()
                    .unwrap_or(left);
                if flag(&batch, "predicted_waiting") {
                    queue_predicted(&mut manager, &mut batch, tick);
                }
                if left <= 0 {
                    break;
                }
            }
            left -= 1;
            let Some([net_id, behaviour_count]) = read(&mut reader, [id_bits, 6]) else {
                return parse("Truncated snapshot entry.");
            };
            let held = identity_of(&mut registry, &net_id.to_variant());
            let Some(identity) = object(&held) else {
                // Not spawned yet or already despawned; the body cannot be skipped without its declarations.
                let removed = registry.get("_recently_removed");
                if !removed.call("has", &[net_id.to_variant()]).booleanize() {
                    manager.call("_note_unknown_entity", &[net_id.to_variant()]);
                }
                return true.to_variant();
            };
            let applied = apply_one(
                &mut manager,
                &identity,
                tick,
                Some(&mut reader),
                behaviour_count,
            );
            if !applied.is_nil() {
                return applied;
            }
            interpolator = member(&manager, "interpolator").unwrap_or(interpolator);
            batch.call("hold", &[interpolator.to_variant(), identity.to_variant()]);
        }
        Variant::nil()
    }

    /// The unchanged list in a part's tail: every id in it applied as an entity with an empty body.
    fn tail(manager: &mut Gd<Object>, reader: &mut Gd<Object>, tick: i64) -> Result<(), Variant> {
        let (Some(interpolator), Some(mut registry)) =
            (member(manager, "interpolator"), member(manager, "registry"))
        else {
            return Ok(());
        };
        let Some(mut batch) = member(&interpolator, "snapshot_batch") else {
            return Ok(());
        };
        let out = batch
            .call(
                "apply_tail",
                &[
                    interpolator.to_variant(),
                    reader.to_variant(),
                    tick.to_variant(),
                    UNCHANGED_TAIL_MARK.to_variant(),
                    MAX_UNCHANGED_LISTED.to_variant(),
                ],
            )
            .try_to::<PackedInt64Array>()
            .unwrap_or_default();
        if out.is_empty() {
            return Err(parse("Bad unchanged-entity list."));
        }
        if flag(&batch, "predicted_waiting") {
            queue_predicted(manager, &mut batch, tick);
        }
        // What the batch does not hold: an entity whose script reads its own state.
        for &net_id in out.as_slice().iter().skip(3) {
            let held = identity_of(&mut registry, &net_id.to_variant());
            let Some(identity) = object(&held) else {
                continue;
            };
            let count = array(identity.get("behaviours")).map_or(0, |list| list.len() as i64);
            let applied = apply_one(manager, &identity, tick, None, count);
            if !applied.is_nil() {
                return Err(applied);
            }
        }
        Ok(())
    }

    /// `Vector2i(part, total)`, or a failure or a behaviour's failed `GSResult`.
    #[func]
    fn trailer(&self, mut manager: Gd<Object>, mut reader: Gd<Object>, tick: i64) -> Variant {
        crate::calls::hit("GSSimNetReceive.trailer");
        const PART_TRAILER_BITS: i64 = 8;
        const TAIL_MIN_BITS: i64 = 16;
        const LEAD_FIELD_BITS: i64 = 12;
        let (mut part, mut total) = (0, 1);
        let bad = |part: i64, total: i64| {
            failure(
                false,
                "Bad snapshot part trailer.",
                format!("part {part} of {total}"),
            )
        };
        if remaining(&reader) >= TAIL_MIN_BITS {
            if let Err(failed) = Self::tail(&mut manager, &mut reader, tick) {
                return failed;
            }
            let Some([at, of]) = read(&mut reader, [4, 4]) else {
                return bad(part, total);
            };
            (part, total) = (at, of + 1);
            if part >= total {
                return bad(part, total);
            }
            // After the trailer: padding, or the input lead.
            if remaining(&reader) >= 2 * LEAD_FIELD_BITS
                && let Some([arrival, offset]) =
                    read(&mut reader, [LEAD_FIELD_BITS, LEAD_FIELD_BITS])
                && let Some(mut clock) = member(&manager, "clock")
            {
                let input_tick = tick + signed(offset, LEAD_FIELD_BITS);
                clock.call(
                    "note_input_lead",
                    &[
                        input_tick.to_variant(),
                        signed(arrival, LEAD_FIELD_BITS).to_variant(),
                    ],
                );
            }
        } else if remaining(&reader) >= PART_TRAILER_BITS {
            let Some([at, of]) = read(&mut reader, [4, 4]) else {
                return bad(part, total);
            };
            (part, total) = (at, of + 1);
            if total < 2 || part >= total {
                return bad(part, total);
            }
        }
        Vector2i::new(part as i32, total as i32).to_variant()
    }

    /// Whether the waiting reconciles are put off because the last flush was dear.
    #[func]
    fn replays_held(&self, mut manager: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNetReceive.replays_held");
        let due = int(&manager, "_replay_due_usec");
        if due == 0 {
            return false;
        }
        if Time::singleton().get_ticks_usec() as i64 >= due {
            put(&mut manager, "_replay_due_usec", 0);
            return false;
        }
        true
    }

    /// Sets when the next flush may run from what this one cost.
    #[func]
    fn note_flush_cost(
        &self,
        mut manager: Gd<Object>,
        spent_usec: i64,
        free_usec: i64,
        most_usec: i64,
    ) {
        crate::calls::hit("GSSimNetReceive.note_flush_cost");
        let share = member(&manager, "config")
            .and_then(|c| c.get("replay_time_share").try_to::<f64>().ok())
            .unwrap_or(0.0);
        if share <= 0.0 || share >= 1.0 || spent_usec < free_usec {
            return;
        }
        let wait = (spent_usec as f64 * (1.0 - share) / share) as i64;
        let now = Time::singleton().get_ticks_usec() as i64;
        put(&mut manager, "_replay_due_usec", now + wait.min(most_usec));
    }

    /// [method ack_said] for a GameSpice Net below level 54: the newest acked tick, or `[code, message, detail]`.
    #[func]
    fn ack(&self, mut manager: Gd<Object>, peer_id: i64, tick: i64, _ring: i64) -> Variant {
        crate::calls::hit("GSSimNetReceive.ack");
        ack(&mut manager, peer_id, tick).unwrap_or_else(|(code, message, detail)| {
            let mut out = VarArray::new();
            out.push(&code.to_variant());
            out.push(&message.to_variant());
            out.push(&GString::from(detail.as_str()).to_variant());
            out.to_variant()
        })
    }

    /// `GSNetManager.receive_ack`: [param peer_id]'s ack of [param tick], as a `GSResult` made by [param result].
    #[func]
    fn ack_said(
        &self,
        mut manager: Gd<Object>,
        peer_id: i64,
        tick: i64,
        result: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetReceive.ack_said");
        answer(ack(&mut manager, peer_id, tick), result)
    }

    /// [method ack_said] of what `encode_ack` wrote.
    #[func]
    fn ack_payload(
        &self,
        mut manager: Gd<Object>,
        peer_id: i64,
        payload: PackedByteArray,
        result: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetReceive.ack_payload");
        answer(
            ack_payload(&mut manager, peer_id, payload.as_slice()),
            result,
        )
    }
}

/// A `GSError` code, the message and the detail.
type Refusal = (&'static str, &'static str, String);

fn answer(taken: Result<Variant, Refusal>, mut result: Gd<Object>) -> Variant {
    match taken {
        Ok(newest) => result.call("success", &[newest]),
        Err((code, message, detail)) => result.call(
            "fail",
            &[
                code.to_variant(),
                message.to_variant(),
                GString::from(detail.as_str()).to_variant(),
            ],
        ),
    }
}

/// The ack in `bytes`, as `encode_ack` wrote it, taken from `peer_id`.
pub(crate) fn ack_payload(
    manager: &mut Gd<Object>,
    peer_id: i64,
    bytes: &[u8],
) -> Result<Variant, Refusal> {
    let mut r = Reader::new(bytes);
    let tick = r.read_bits(32);
    if r.exhausted {
        return Err(("parse", "Truncated acknowledgement.", String::new()));
    }
    ack(manager, peer_id, tick)
}

/// Takes a peer's ack of `tick`: the newest tick it acked.
fn ack(manager: &mut Gd<Object>, peer_id: i64, tick: i64) -> Result<Variant, Refusal> {
    // Two ack windows, as `GSNetManager._acked_ring_size`.
    let ring = member(manager, "config").map_or(0, |config| {
        2 * int(&config, "ack_window_snapshots") * crate::net_tables::ticks_per_snapshot(&config)
    });
    if !flag(manager, "is_server") {
        return Err((
            "forbidden",
            "Only a server receives acknowledgements.",
            String::new(),
        ));
    }
    let Ok(mut acks) = manager.get("_acks").try_to::<VarDictionary>() else {
        return Ok(Variant::nil());
    };
    let Some(newest) = acks.get(peer_id) else {
        return Err(("state", "No such peer.", format!("peer {peer_id}")));
    };
    let newest = newest.try_to::<i64>().unwrap_or(0);
    let last = int(manager, "_last_snapshot_tick");
    // An ack for a tick never sent would confirm baselines the peer cannot hold.
    if tick < 0 || tick > last {
        return Err((
            "invalid",
            "Acknowledged a snapshot that was never sent.",
            format!("peer {peer_id} claimed tick {tick}; the newest is {last}"),
        ));
    }
    // Tick 0 is a peer that has applied nothing yet: it must not use up the one re-send. The manager
    // holds `false` for every new peer, so test the value, not the key.
    if tick > 0
        && let Ok(mut wired) = manager.get("_ack_wired").try_to::<VarDictionary>()
        && !wired.get(peer_id).is_some_and(|v| v.booleanize())
    {
        wired.set(peer_id, true);
        manager.call(
            "_first_ack",
            &[peer_id.to_variant(), (ring / 2).to_variant()],
        );
    }
    let newest = newest.max(tick);
    acks.set(peer_id, newest);
    // Which snapshots got there, one by one: what later sends decode against.
    if ring > 0
        && let Ok(mut rings) = manager.get("_acked_rings").try_to::<VarDictionary>()
    {
        let mut held = rings
            .get(peer_id)
            .and_then(|row| row.try_to::<PackedInt64Array>().ok())
            .unwrap_or_default();
        if held.len() as i64 != ring {
            held = PackedInt64Array::new();
            held.resize(ring as usize);
            held.fill(-1);
        }
        held[(tick % ring) as usize] = tick;
        rings.set(peer_id, &held);
    }
    if flag(manager, "_ledger_live")
        && let Ok(mut queued) = manager.get("_ledger_acks").try_to::<PackedInt64Array>()
    {
        queued.push(peer_id);
        queued.push(tick);
        queued.push(ring);
        manager.set("_ledger_acks", &queued.to_variant());
    }
    Ok(newest.to_variant())
}
