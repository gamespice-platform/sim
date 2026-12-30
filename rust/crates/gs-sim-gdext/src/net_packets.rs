//! `GSSimNetPackets`: one call for each snapshot or message that arrives or leaves, and the
//! counters it moves. The registry's and the manager's scripts keep the state, `GSNetMessage`
//! subclasses still read, validate and handle in script.

use crate::game_frame::obj as object;
use crate::net_glue::{add, fail, fail_with, flag, int, success, whole};
use crate::net_say;
use godot::classes::Time;
use godot::prelude::*;

/// `GSNetMessageRegistry.MAX_BODY_BITS`.
const MAX_BODY_BITS: i64 = 1 << 24;
pub(crate) const ID_BITS: i64 = 32;
/// `GSNetMessage.Delivery.RELIABLE`.
const RELIABLE: i64 = 0;
/// `GSNetMessage.Direction`.
const TO_CLIENT: i64 = 0;
const TO_SERVER: i64 = 1;
/// The span the rates are measured over.
const WINDOW_MS: i64 = 1000;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetPackets {}

fn has(table: &Variant, key: &Variant) -> bool {
    table.call("has", std::slice::from_ref(key)).booleanize()
}

fn entry(table: &Variant, key: &Variant) -> Variant {
    table.call("get", std::slice::from_ref(key))
}

fn field(table: &Variant, key: &str) -> Variant {
    table.call("get", &[key.to_variant()])
}

/// Closes the rate window when it is due: `GSNetStats.roll`.
pub(crate) fn roll(stats: &mut Gd<Object>) {
    let now = Time::singleton().get_ticks_msec() as i64 + whole(stats, "clock_skew_ms");
    let elapsed = now - whole(stats, "_window_started_ms");
    if elapsed < WINDOW_MS {
        return;
    }
    let seconds = elapsed as f64 / 1000.0;
    for (rate, window) in [
        ("bytes_sent_per_sec", "_window_bytes_sent"),
        ("bytes_received_per_sec", "_window_bytes_received"),
        ("packets_sent_per_sec", "_window_packets_sent"),
    ] {
        let moved = whole(stats, window) as f64 / seconds;
        stats.set(rate, &moved.to_variant());
        stats.set(window, &0.to_variant());
    }
    stats.set("_window_started_ms", &now.to_variant());
}

/// `GSNetStats.note_sent_many`.
pub(crate) fn sent(stats: &mut Gd<Object>, bytes: i64, packets: i64, messages: i64) {
    add(stats, "bytes_sent", bytes);
    add(stats, "packets_sent", packets);
    add(stats, "messages_sent", messages);
    add(stats, "_window_bytes_sent", bytes);
    add(stats, "_window_packets_sent", packets);
    roll(stats);
}

/// `GSNetStats.note_received`.
fn received(stats: &mut Gd<Object>, bytes: i64, messages: i64) {
    add(stats, "bytes_received", bytes);
    add(stats, "packets_received", 1);
    add(stats, "messages_received", messages);
    add(stats, "_window_bytes_received", bytes);
    roll(stats);
}

/// Reports a message's bytes to the profiler through `GSNetCostProbe`, called only while one could
/// be recording: [param probe] has not looked for it yet, or found one that is on.
pub(crate) fn note_probe(probe: &mut Gd<Object>, class: &Variant, out: bool, bytes: i64) {
    if flag(probe, "_looked") {
        let on = object(probe, "_script").is_some_and(|script| flag(&script, "enabled"));
        if !on {
            return;
        }
    }
    let direction = i64::from(out);
    probe.call(
        "note",
        &[class.clone(), direction.to_variant(), bytes.to_variant()],
    );
}

fn name(text: &str) -> Variant {
    StringName::from(text).to_variant()
}

/// Whether the simulated latency kept the call for later.
fn delayed(manager: &Gd<Object>, method: &str, args: &[Variant]) -> bool {
    let Some(latency) = object(manager, "latency") else {
        return false;
    };
    if crate::game_frame::num(&latency, "_effective") <= 0.0 {
        return false;
    }
    let mut bound = VarArray::new();
    for arg in args {
        bound.push(arg);
    }
    let later = Callable::from_object_method(manager, method).to_variant();
    let later = later.call("bindv", &[bound.to_variant()]);
    crate::net_latency::hold(&latency, &later);
    true
}

/// Reads one snapshot payload into the world. Returns the `GSResult`.
fn read_snapshot(
    manager: &mut Gd<Object>,
    size: i64,
    reader: &mut Gd<Object>,
    result: &mut Gd<Object>,
    probe: &mut Gd<Object>,
    id_bits: i64,
) -> Variant {
    if flag(manager, "is_server") {
        let code = "forbidden".to_variant();
        return fail(result, &code, "A server does not receive snapshots.");
    }
    let (Some(mut stats), Some(mut receive)) =
        (object(manager, "stats"), object(manager, "_receive"))
    else {
        return fail(result, &"state".to_variant(), "The manager is not set up.");
    };
    received(&mut stats, size, 1);
    note_probe(probe, &name("snapshot"), false, size);
    let head = net_say::read(reader, |r| (r.read_bits(32), r.read_bits(12)));
    let Some((tick, count)) = head else {
        stats.call("note_decode_failure", &[]);
        let code = "parse".to_variant();
        return fail(result, &code, "Truncated snapshot header.");
    };
    let (tick, count) = (tick.to_variant(), count.to_variant());
    let me = manager.to_variant();
    let applied = receive.call("admit", &[me.clone(), tick.clone()]);
    if !applied.is_nil() {
        return success(result, &applied);
    }
    let walked = receive.call(
        "entities",
        &[
            me.clone(),
            reader.to_variant(),
            count,
            tick.clone(),
            id_bits.to_variant(),
        ],
    );
    if walked.get_type() == VariantType::BOOL {
        return success(result, &tick);
    }
    if !walked.is_nil() {
        return manager.call("_failed_read", &[walked]);
    }
    let trailer = receive.call("trailer", &[me, reader.to_variant(), tick.clone()]);
    let Ok(part) = trailer.try_to::<Vector2i>() else {
        return manager.call("_failed_read", &[trailer]);
    };
    manager.set("_receiving_total", &part.y.to_variant());
    let mask = whole(manager, "_receiving_mask") | (1i64 << (part.x & 63));
    manager.set("_receiving_mask", &mask.to_variant());
    // Only here and once every part is in: an ack means the whole snapshot was applied, and a tick
    // with a part missing is never acknowledged, so the server re-sends it.
    if mask == (1i64 << (part.y & 63)).wrapping_sub(1) {
        manager.set("_applied_snapshot_tick", &tick);
    }
    manager.emit_signal("snapshot_applied", std::slice::from_ref(&tick));
    success(result, &tick)
}

/// Why the server turns a payload down before reading it, or nothing.
fn refused(
    manager: &Gd<Object>,
    stats: &mut Gd<Object>,
    result: &mut Gd<Object>,
    size: i64,
    from: i64,
) -> Option<Variant> {
    let config = object(manager, "config")?;
    if size > whole(&config, "max_client_payload") {
        stats.call("note_decode_failure", &[]);
        let detail = format!("{size} bytes from peer {from}");
        let code = "invalid".to_variant();
        let said = "Payload from a client is too large.";
        return Some(fail_with(result, &code, said, &detail));
    }
    let mut limiter = object(manager, "_message_limiter")?;
    if limiter.call("allow", &[from.to_variant()]).booleanize() {
        return None;
    }
    stats.call("note_rate_limited", &[]);
    let detail = format!("peer {from}");
    let code = "rate_limited".to_variant();
    let said = "Peer is sending too fast.";
    Some(fail_with(result, &code, said, &detail))
}

/// Whether a message of this id is one to pass over: unknown here, or a name the two ends disagree on.
fn passed_over(registry: &Gd<Object>, from: &Variant, id: &Variant) -> bool {
    let peer = entry(&registry.get("_peers"), from);
    if !peer.is_nil() && has(&field(&peer, "blocked"), id) {
        return true;
    }
    !has(&registry.get("_by_id"), id)
}

#[godot_api]
impl GSSimNetPackets {
    /// `GSNetStats.note_received`.
    #[func]
    fn received(&self, mut stats: Gd<Object>, bytes: i64, messages: i64) {
        crate::calls::hit("GSSimNetPackets.received");
        received(&mut stats, bytes, messages);
    }

    /// `GSNetStats.note_sent` and `note_sent_many`.
    #[func]
    fn sent(&self, mut stats: Gd<Object>, bytes: i64, packets: i64, messages: i64) {
        crate::calls::hit("GSSimNetPackets.sent");
        sent(&mut stats, bytes, packets, messages);
    }

    /// `GSNetStats.roll`.
    #[func]
    fn roll(&self, mut stats: Gd<Object>) {
        crate::calls::hit("GSSimNetPackets.roll");
        roll(&mut stats);
    }

    /// `GSNetManager.receive_snapshot`: read now, or kept while latency is simulated.
    #[func]
    fn receive_snapshot(
        &self,
        mut manager: Gd<Object>,
        payload: Variant,
        mut result: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.receive_snapshot");
        if delayed(&manager, "_apply_snapshot", std::slice::from_ref(&payload)) {
            return success(&mut result, &true.to_variant());
        }
        manager.call("_apply_snapshot", &[payload])
    }

    /// `GSNetManager._apply_snapshot`. [param reader] is a `GSNetReader` on the payload.
    #[func]
    fn apply_snapshot(
        &self,
        mut manager: Gd<Object>,
        size: i64,
        mut reader: Gd<Object>,
        mut result: Gd<Object>,
        mut probe: Gd<Object>,
        id_bits: i64,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.apply_snapshot");
        let started = Time::singleton().get_ticks_usec() as i64;
        let answer = read_snapshot(
            &mut manager,
            size,
            &mut reader,
            &mut result,
            &mut probe,
            id_bits,
        );
        if field(&answer, "ok").booleanize()
            && let Some(clock) = object(&manager, "clock")
        {
            manager.set("_snapshot_heard_tick", &clock.get("tick"));
        }
        let spent = Time::singleton().get_ticks_usec() as i64 - started;
        add(&mut manager, "_perf_snapshot_usec", spent);
        add(&mut manager, "_perf_snapshots", 1);
        answer
    }

    /// `GSNetManager.receive`: read now, or kept while latency is simulated.
    #[func]
    fn receive(
        &self,
        mut manager: Gd<Object>,
        payload: Variant,
        from: i64,
        mut result: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.receive");
        let args = [payload, from.to_variant()];
        if delayed(&manager, "_receive_now", &args) {
            return success(&mut result, &true.to_variant());
        }
        manager.call("_receive_now", &args)
    }

    /// `GSNetManager._receive_now`. Rate-limited per peer on the server: every message costs work.
    #[func]
    fn receive_now(
        &self,
        manager: Gd<Object>,
        size: i64,
        from: i64,
        reader: Gd<Object>,
        mut result: Gd<Object>,
        mut probe: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.receive_now");
        let (Some(mut stats), Some(mut messages)) =
            (object(&manager, "stats"), object(&manager, "messages"))
        else {
            return fail(
                &mut result,
                &"state".to_variant(),
                "The manager is not set up.",
            );
        };
        received(&mut stats, size, 1);
        let server = flag(&manager, "is_server");
        if server && let Some(no) = refused(&manager, &mut stats, &mut result, size, from) {
            return no;
        }
        let decoded = messages.call(
            "decode",
            &[reader.to_variant(), from.to_variant(), server.to_variant()],
        );
        if !field(&decoded, "ok").booleanize() {
            // A refused schema is not a decode failure: it decoded, and said the two ends cannot
            // play. It is reported through `peer_schema_refused`, not as noise.
            let code = decoded.call("code", &[]).stringify().to_string();
            if code == "forbidden" {
                stats.call("note_direction_violation", &[]);
            } else if code != "version" {
                stats.call("note_decode_failure", &[]);
            }
            return decoded;
        }
        // Null is a message there is nothing to hand a game: a peer's schema table, a type this end
        // does not have, or anything from a refused peer. A peer one build ahead sends exactly this.
        let message = field(&decoded, "value");
        if message.is_nil() {
            note_probe(&mut probe, &name("schema"), false, size);
            return success(&mut result, &false.to_variant());
        }
        note_probe(&mut probe, &net_say::type_name(&message), false, size);
        messages.call("dispatch", &[message]);
        success(&mut result, &true.to_variant())
    }

    /// `GSNetManager.send`. [param writer] is an empty `GSNetWriter`.
    #[func]
    fn send(
        &self,
        manager: Gd<Object>,
        message: Variant,
        peer: i64,
        mut writer: Gd<Object>,
        mut result: Gd<Object>,
        mut probe: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.send");
        let send = manager.get("send_fn");
        let (true, Some(mut stats), Some(mut messages)) = (
            send.call("is_valid", &[]).booleanize(),
            object(&manager, "stats"),
            object(&manager, "messages"),
        ) else {
            return fail(
                &mut result,
                &"state".to_variant(),
                "No send function is set.",
            );
        };
        let encoded = messages.call("encode", &[message.clone(), writer.to_variant()]);
        if !field(&encoded, "ok").booleanize() {
            return encoded;
        }
        let payload = net_say::to_bytes(&mut writer);
        let size = payload.len() as i64;
        let kind = net_say::type_name(&message);
        let known = entry(&messages.get("_by_name"), &kind);
        let delivery = if known.is_nil() {
            RELIABLE.to_variant()
        } else {
            field(&known, "delivery")
        };
        send.call("call", &[peer.to_variant(), payload.to_variant(), delivery]);
        sent(&mut stats, size, 1, 1);
        note_probe(&mut probe, &kind, true, size);
        success(&mut result, &size.to_variant())
    }

    /// `GSNetMessageRegistry.decode`: a message, or null for one there is nothing to dispatch for.
    #[func]
    fn decode(
        &self,
        mut registry: Gd<Object>,
        mut reader: Gd<Object>,
        from: i64,
        server: bool,
        mut result: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.decode");
        if !flag(&registry, "_sealed") {
            registry.call("seal", &[]);
        }
        let parse = "parse".to_variant();
        let head = net_say::read(&mut reader, |r| (r.read_bits(ID_BITS), r.read_varint()));
        let Some((id, bits)) = head else {
            return fail(&mut result, &parse, "Truncated message header.");
        };
        let id = id.to_variant();
        let body = if bits <= MAX_BODY_BITS {
            net_say::take_bits(&mut reader, bits)
        } else {
            Variant::nil()
        };
        if body.is_nil() {
            let detail = format!("{bits} bits claimed, from peer {from}");
            let said = "Truncated message body.";
            return fail_with(&mut result, &parse, said, &detail);
        }
        let nothing = Variant::nil();
        let peer = from.to_variant();
        if int(&id) == 0 {
            let adopted = registry.call("adopt_peer_schema", &[peer, body, server.to_variant()]);
            if field(&adopted, "ok").booleanize() {
                return success(&mut result, &nothing);
            }
            return adopted;
        }
        // Nothing from a peer whose schema was refused is understood: the host is about to drop it.
        if has(&registry.get("_refused"), &peer) {
            return success(&mut result, &nothing);
        }
        if passed_over(&registry, &peer, &id) {
            add(&mut registry, "skipped", 1);
            let noted = entry(&registry.get("_skipped_noted"), &peer);
            if noted.is_nil() || !has(&noted, &id) {
                registry.call("_note_skipped", &[peer, id, bits.to_variant()]);
            }
            return success(&mut result, &nothing);
        }
        let kind = entry(&registry.get("_by_id"), &id);
        let known = entry(&registry.get("_by_name"), &kind);
        let direction = int(&field(&known, "direction"));
        let wrong = if server && direction == TO_CLIENT {
            Some((
                "A client sent a server-to-client message.",
                format!("type '{kind}' from peer {from}"),
            ))
        } else if !server && direction == TO_SERVER {
            Some((
                "The server sent a client-to-server message.",
                format!("type '{kind}'"),
            ))
        } else {
            None
        };
        if let Some((said, detail)) = wrong {
            let code = "forbidden".to_variant();
            return fail_with(&mut result, &code, said, &detail);
        }
        let message = field(&known, "script").call("new", &[]);
        message.call("set", &[name("sender_peer_id"), peer]);
        message.call("read", &[body]);
        // A body that ran out is not a failure: its length was framed and checked above, so a short
        // one is a sender whose version of this message had fewer fields.
        let valid = message.call("validate", &[]);
        if !field(&valid, "ok").booleanize() {
            let said = format!("Message '{kind}' failed validation.");
            return valid.call("wrap", &[said.to_variant()]);
        }
        success(&mut result, &message)
    }

    /// `GSNetMessageRegistry.dispatch`: a decoded message to its handler.
    #[func]
    fn dispatch(&self, mut registry: Gd<Object>, message: Variant) {
        crate::calls::hit("GSSimNetPackets.dispatch");
        if message.is_nil() {
            return;
        }
        let kind = net_say::type_name(&message);
        let known = entry(&registry.get("_by_name"), &kind);
        if known.is_nil() {
            return;
        }
        let handler = field(&known, "handler");
        if handler.call("is_valid", &[]).booleanize() {
            handler.call("call", &[message]);
        } else if !has(&registry.get("_warned_missing"), &kind) {
            registry.call("_warn_missing", &[kind]);
        }
    }
}
