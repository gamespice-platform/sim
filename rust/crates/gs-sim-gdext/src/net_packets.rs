//! `GSSimNetPackets`: one call for each snapshot or message that arrives or leaves, and the
//! counters it moves. The registry's and the manager's scripts keep the state, `GSNetMessage`
//! subclasses still read, validate and handle in script.

use crate::game_frame::obj as object;
use crate::gs_net::receive::GSSimNetReceive;
use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter};
use crate::net_frame::GSSimNetManagerNode;
use crate::net_glue::GSSimNetGlue;
use crate::net_glue::{add, fail, fail_with, flag, int, success, whole};
use crate::net_say;
use crate::stock::Stock;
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

static REGISTRY: Stock = Stock::new(
    "gs_net_message_registry.gd",
    &["encode", "decode", "dispatch", "id_of"],
);
static MANAGER: Stock = Stock::new(
    "gs_net_manager.gd",
    &[
        "receive_snapshot",
        "_apply_snapshot",
        "receive",
        "_receive_now",
        "_failed_read",
    ],
);
static EVENT: Stock = Stock::new(
    "fc_event.gd",
    &[
        "_type_name",
        "type_name",
        "_write",
        "write",
        "_read",
        "read",
        "_validate",
        "validate",
    ],
);
static REQUEST: Stock = Stock::new(
    "fc_request.gd",
    &[
        "_type_name",
        "type_name",
        "_write",
        "write",
        "_read",
        "read",
        "_validate",
        "validate",
    ],
);

fn arena(message: &Gd<Object>, mask: u32) -> Option<(&'static str, i64)> {
    if EVENT.extends(message) && EVENT.own(message) & mask == 0 {
        return Some(("arena.event", 1 << 20));
    }
    if REQUEST.extends(message) && REQUEST.own(message) & mask == 0 {
        return Some(("arena.request", 2048));
    }
    None
}

pub(crate) fn stock_name(message: &Gd<Object>) -> Option<Variant> {
    arena(message, 3).map(|(kind, _)| name(kind))
}

fn write_arena(message: &Gd<Object>, writer: &mut GSSimNetWriter) {
    let bytes = message.get("body").to::<PackedByteArray>();
    writer.bits.write_bits(whole(message, "kind"), 5);
    writer.bits.write_bytes(bytes.as_slice());
}

fn read_arena(message: &mut Gd<Object>, reader: &mut gs_sim_snapshot::Reader, limit: i64) {
    message.set("kind", &reader.read_bits(5).to_variant());
    message.set(
        "body",
        &PackedByteArray::from(reader.read_bytes(limit)).to_variant(),
    );
}

pub(crate) fn encode_body(
    message: &Gd<Object>,
    writer_type: &mut Gd<Object>,
) -> Option<Gd<Object>> {
    if arena(message, 12).is_some() {
        let mut writer = GSSimNetWriter::new_gd();
        write_arena(message, &mut writer.bind_mut());
        return Some(writer.upcast());
    }
    let body = writer_type.call("new", &[]).try_to::<Gd<Object>>().ok()?;
    message.clone().call("write", &[body.to_variant()]);
    Some(body)
}

fn body_reader(registry: &Gd<Object>, bytes: &PackedByteArray, bits: i64) -> Option<Gd<Object>> {
    let mut factory = object(registry, "_reader_type")?;
    let mut body = factory
        .call("new", &[bytes.to_variant()])
        .try_to::<Gd<Object>>()
        .ok()?;
    body.set("_end_bits", &bits.to_variant());
    Some(body)
}

fn failed(
    manager: &mut Gd<Object>,
    stats: Gd<Object>,
    result: &Gd<Object>,
    failure: Variant,
) -> Variant {
    if MANAGER.own(manager) & 16 != 0 {
        return manager.call("_failed_read", &[failure]);
    }
    GSSimNetGlue::new_gd().bind().failed_read(
        stats,
        failure,
        result.clone(),
        "version".to_variant(),
        "parse".to_variant(),
    )
}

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
    let (Some(mut stats), Some(receive)) = (
        object(manager, "stats"),
        object(manager, "_receive").and_then(|o| o.try_cast::<GSSimNetReceive>().ok()),
    ) else {
        return fail(result, &"state".to_variant(), "The manager is not set up.");
    };
    received(&mut stats, size, 1);
    note_probe(probe, &name("snapshot"), false, size);
    let head = net_say::read(reader, |r| (r.read_bits(32), r.read_bits(12)));
    let Some((tick, count)) = head else {
        add(&mut stats, "decode_failures", 1);
        let code = "parse".to_variant();
        return fail(result, &code, "Truncated snapshot header.");
    };
    let applied = receive.bind().admit(manager.clone(), tick);
    if !applied.is_nil() {
        return success(result, &applied);
    }
    let walked = receive
        .bind()
        .entities(manager.clone(), reader.clone(), count, tick, id_bits);
    let tick_value = tick.to_variant();
    if walked.get_type() == VariantType::BOOL {
        return success(result, &tick_value);
    }
    if !walked.is_nil() {
        return failed(manager, stats, result, walked);
    }
    let trailer = receive
        .bind()
        .trailer(manager.clone(), reader.clone(), tick);
    let Ok(part) = trailer.try_to::<Vector2i>() else {
        return failed(manager, stats, result, trailer);
    };
    manager.set("_receiving_total", &part.y.to_variant());
    let mask = whole(manager, "_receiving_mask") | (1i64 << (part.x & 63));
    manager.set("_receiving_mask", &mask.to_variant());
    // Only here and once every part is in: an ack means the whole snapshot was applied, and a tick
    // with a part missing is never acknowledged, so the server re-sends it.
    if mask == (1i64 << (part.y & 63)).wrapping_sub(1) {
        manager.set("_applied_snapshot_tick", &tick_value);
    }
    manager.emit_signal("snapshot_applied", std::slice::from_ref(&tick_value));
    success(result, &tick_value)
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
        add(stats, "decode_failures", 1);
        let detail = format!("{size} bytes from peer {from}");
        let code = "invalid".to_variant();
        let said = "Payload from a client is too large.";
        return Some(fail_with(result, &code, said, &detail));
    }
    let mut limiter = object(manager, "_message_limiter")?;
    if crate::gs_combat::resolve::allow_peer(&mut limiter, from) {
        return None;
    }
    add(stats, "rate_limited", 1);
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
    #[func]
    fn write_body(&self, message: Gd<Object>, mut writer: Gd<GSSimNetWriter>) {
        write_arena(&message, &mut writer.bind_mut());
    }

    #[func]
    fn read_body(&self, mut message: Gd<Object>, mut reader: Gd<GSSimNetReader>, limit: i64) {
        reader
            .bind_mut()
            .cursor(|r| read_arena(&mut message, r, limit));
    }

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
    pub(crate) fn receive_snapshot(
        &self,
        mut manager: Gd<Object>,
        payload: Variant,
        mut result: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimNetPackets.receive_snapshot");
        if delayed(&manager, "_apply_snapshot", std::slice::from_ref(&payload)) {
            return success(&mut result, &true.to_variant());
        }
        if MANAGER.own(&manager) & 2 != 0 {
            return manager.call("_apply_snapshot", &[payload]);
        }
        let Ok(bytes) = payload.try_to::<PackedByteArray>() else {
            return Variant::nil();
        };
        self.snapshot_now(manager, bytes, result)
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
    pub(crate) fn receive(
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
        if MANAGER.own(&manager) & 8 != 0 {
            return manager.call("_receive_now", &args);
        }
        let Ok(bytes) = args[0].try_to::<PackedByteArray>() else {
            return Variant::nil();
        };
        self.message_now(manager, bytes, from, result)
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
        let decoded = if REGISTRY.own(&messages) & 2 != 0 {
            messages.call("decode", &vslice![reader, from, server])
        } else {
            self.decode(messages.clone(), reader, from, server, result.clone())
        };
        if !field(&decoded, "ok").booleanize() {
            // A refused schema is not a decode failure: it decoded, and said the two ends cannot
            // play. It is reported through `peer_schema_refused`, not as noise.
            let code = decoded.call("code", &[]).stringify().to_string();
            if code == "forbidden" {
                add(&mut stats, "direction_violations", 1);
            } else if code != "version" {
                add(&mut stats, "decode_failures", 1);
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
        if REGISTRY.own(&messages) & 4 != 0 {
            messages.call("dispatch", &[message]);
        } else {
            self.dispatch(messages, message);
        }
        success(&mut result, &true.to_variant())
    }

    /// `GSNetManager.send`. [param writer] is an empty `GSNetWriter`.
    #[func]
    pub(crate) fn send(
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
        let encoded = if REGISTRY.own(&messages) & 1 != 0 {
            messages.call("encode", &[message.clone(), writer.to_variant()])
        } else {
            let (Some(message), Some(factory)) = (
                message.try_to::<Gd<Object>>().ok(),
                object(&manager, "_writer_type"),
            ) else {
                return Variant::nil();
            };
            GSSimNetGlue::new_gd().bind().encode(
                messages.clone(),
                message,
                writer.clone(),
                factory,
                result.clone(),
                "invalid".to_variant(),
            )
        };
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
            net_say::body_bytes(&mut reader, bits)
        } else {
            None
        };
        let Some(body) = body else {
            let detail = format!("{bits} bits claimed, from peer {from}");
            return fail_with(&mut result, &parse, "Truncated message body.", &detail);
        };
        let nothing = Variant::nil();
        let peer = from.to_variant();
        if int(&id) == 0 {
            let Some(body) = body_reader(&registry, &body, bits) else {
                return fail(&mut result, &parse, "No reader for the peer schema.");
            };
            let adopted = registry.call(
                "adopt_peer_schema",
                &[peer, body.to_variant(), server.to_variant()],
            );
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
        let Ok(mut obj) = message.try_to::<Gd<Object>>() else {
            return fail(&mut result, &parse, "Message construction failed.");
        };
        obj.set("sender_peer_id", &peer);
        if let Some((_, limit)) = arena(&obj, 48) {
            read_arena(
                &mut obj,
                &mut gs_sim_snapshot::Reader::at(body.as_slice(), 0, bits),
                limit,
            );
        } else {
            let Some(body) = body_reader(&registry, &body, bits) else {
                return fail(&mut result, &parse, "No reader for the message.");
            };
            obj.call("read", &[body.to_variant()]);
        }
        // A short body may come from an older sender. Validate the message as it stands.
        if arena(&obj, 192).is_some() {
            let code = whole(&obj, "kind");
            if code < 0 || code >= whole(&obj, "_kind_limit") {
                return fail(
                    &mut result,
                    &"invalid".to_variant(),
                    &format!("Unknown message kind {code}."),
                );
            }
        } else {
            let valid = obj.call("validate", &[]);
            if !field(&valid, "ok").booleanize() {
                let said = format!("Message '{kind}' failed validation.");
                return valid.call("wrap", &[said.to_variant()]);
            }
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
        if let Ok(handler) = handler.try_to::<Callable>()
            && handler.is_valid()
        {
            #[cfg(feature = "present")]
            if crate::fatal_contact::event_wire::dispatch(&handler, &message) {
                return;
            }
            handler.call(&[message]);
        } else if !has(&registry.get("_warned_missing"), &kind) {
            registry.call("_warn_missing", &[kind]);
        }
    }
}

fn packet_reader(bytes: PackedByteArray) -> Gd<Object> {
    let mut reader = GSSimNetReader::new_gd();
    reader.bind_mut()._bytes = bytes;
    reader.upcast()
}

impl GSSimNetPackets {
    fn snapshot_now(
        &self,
        manager: Gd<Object>,
        bytes: PackedByteArray,
        result: Gd<Object>,
    ) -> Variant {
        let Some(probe) = object(&manager, "_packet_probe") else {
            return Variant::nil();
        };
        self.apply_snapshot(
            manager,
            bytes.len() as i64,
            packet_reader(bytes),
            result,
            probe,
            24,
        )
    }

    fn message_now(
        &self,
        manager: Gd<Object>,
        bytes: PackedByteArray,
        from: i64,
        result: Gd<Object>,
    ) -> Variant {
        let Some(probe) = object(&manager, "_packet_probe") else {
            return Variant::nil();
        };
        self.receive_now(
            manager,
            bytes.len() as i64,
            from,
            packet_reader(bytes),
            result,
            probe,
        )
    }
}

pub(crate) fn snapshot(
    mut manager: Gd<Object>,
    payload: PackedByteArray,
    result: Gd<Object>,
) -> Variant {
    if MANAGER.own(&manager) & 1 != 0 || !MANAGER.extends(&manager) {
        return manager.call("receive_snapshot", &[payload.to_variant()]);
    }
    GSSimNetPackets {}.receive_snapshot(manager, payload.to_variant(), result)
}

pub(crate) fn packet(
    mut manager: Gd<Object>,
    payload: PackedByteArray,
    from: i64,
    result: Gd<Object>,
) -> Variant {
    if MANAGER.own(&manager) & 4 != 0 || !MANAGER.extends(&manager) {
        return manager.call("receive", &vslice![payload, from]);
    }
    GSSimNetPackets {}.receive(manager, payload.to_variant(), from, result)
}

#[godot_api(secondary)]
impl GSSimNetManagerNode {
    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        let manager = this.upcast::<Object>();
        let Some(result) = object(&manager, "_packet_result") else {
            return Variant::nil();
        };
        GSSimNetPackets {}.receive_snapshot(manager, payload.to_variant(), result)
    }

    #[func(gd_self)]
    fn _apply_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        let manager = this.upcast::<Object>();
        let Some(result) = object(&manager, "_packet_result") else {
            return Variant::nil();
        };
        GSSimNetPackets {}.snapshot_now(manager, payload, result)
    }

    #[func(gd_self)]
    fn receive(this: Gd<Self>, payload: PackedByteArray, from_peer_id: i64) -> Variant {
        let manager = this.upcast::<Object>();
        let Some(result) = object(&manager, "_packet_result") else {
            return Variant::nil();
        };
        GSSimNetPackets {}.receive(manager, payload.to_variant(), from_peer_id, result)
    }

    #[func(gd_self)]
    fn _receive_now(this: Gd<Self>, payload: PackedByteArray, from_peer_id: i64) -> Variant {
        let manager = this.upcast::<Object>();
        let Some(result) = object(&manager, "_packet_result") else {
            return Variant::nil();
        };
        GSSimNetPackets {}.message_now(manager, payload, from_peer_id, result)
    }

    #[func(gd_self)]
    fn send(this: Gd<Self>, message: Gd<Object>, #[opt(default = 0)] peer_id: i64) -> Variant {
        let manager = this.upcast::<Object>();
        let (Some(result), Some(probe)) = (
            object(&manager, "_packet_result"),
            object(&manager, "_packet_probe"),
        ) else {
            return Variant::nil();
        };
        GSSimNetPackets {}.send(
            manager,
            message.to_variant(),
            peer_id,
            GSSimNetWriter::new_gd().upcast(),
            result,
            probe,
        )
    }
}
