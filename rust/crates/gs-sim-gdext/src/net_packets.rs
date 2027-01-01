//! `GSSimNetPackets`: one call for each snapshot or message that arrives or leaves, and the
//! counters it moves. The registry's and the manager's scripts keep the state, `GSNetMessage`
//! subclasses still read, validate and handle in script.

mod batch;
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
    &[
        "encode",
        "decode",
        "dispatch",
        "id_of",
        "_note_skipped",
        "_warn_missing",
    ],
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
const MESSAGE_HOOKS: &[&str] = &[
    "_type_name",
    "type_name",
    "_write",
    "write",
    "_read",
    "read",
    "_validate",
    "validate",
];
static EVENT: Stock = Stock::new("fc_event.gd", MESSAGE_HOOKS);
static REQUEST: Stock = Stock::new("fc_request.gd", MESSAGE_HOOKS);
static WIPEOUT: Stock = Stock::new("wo_event.gd", MESSAGE_HOOKS);
static WIPEOUT_REQUEST: Stock = Stock::new("wo_request.gd", MESSAGE_HOOKS);
static AIRDRIFT_EVENT: Stock = Stock::new("airdrift_event.gd", MESSAGE_HOOKS);
static AIRDRIFT_REQUEST: Stock = Stock::new("airdrift_request.gd", MESSAGE_HOOKS);
static HUNGRY_EVENT: Stock = Stock::new("hungry_event.gd", MESSAGE_HOOKS);
static HUNGRY_REQUEST: Stock = Stock::new("hungry_request.gd", MESSAGE_HOOKS);
static TPL_EVENT: Stock = Stock::new("tpl_event.gd", MESSAGE_HOOKS);
static TPL_REQUEST: Stock = Stock::new("tpl_request.gd", MESSAGE_HOOKS);
static LM_EVENT: Stock = Stock::new("lm_event.gd", MESSAGE_HOOKS);
static LM_REQUEST: Stock = Stock::new("lm_request.gd", MESSAGE_HOOKS);
static MM_EVENT: Stock = Stock::new("mm_event.gd", MESSAGE_HOOKS);
static MM_REQUEST: Stock = Stock::new("mm_request.gd", MESSAGE_HOOKS);
static HS_EVENT: Stock = Stock::new("hs_event.gd", MESSAGE_HOOKS);
static HS_REQUEST: Stock = Stock::new("hs_request.gd", MESSAGE_HOOKS);
static DD_EVENT: Stock = Stock::new("dd_event.gd", MESSAGE_HOOKS);
static DD_REQUEST: Stock = Stock::new("dd_request.gd", MESSAGE_HOOKS);
static DR_EVENT: Stock = Stock::new("dr_event.gd", MESSAGE_HOOKS);
static DR_REQUEST: Stock = Stock::new("dr_request.gd", MESSAGE_HOOKS);
static PH_EVENT: Stock = Stock::new("ph_event.gd", MESSAGE_HOOKS);
static PH_REQUEST: Stock = Stock::new("ph_request.gd", MESSAGE_HOOKS);
static PG_EVENT: Stock = Stock::new("playlot_event.gd", MESSAGE_HOOKS);
static PG_REQUEST: Stock = Stock::new("playlot_request.gd", MESSAGE_HOOKS);
static BFH_EVENT: Stock = Stock::new("bfh_event.gd", MESSAGE_HOOKS);
static BFH_REQUEST: Stock = Stock::new("bfh_request.gd", MESSAGE_HOOKS);
static SC_EVENT: Stock = Stock::new("sc_event.gd", MESSAGE_HOOKS);
static SC_REQUEST: Stock = Stock::new("sc_request.gd", MESSAGE_HOOKS);
static ZZ_EVENT: Stock = Stock::new("zz_event.gd", MESSAGE_HOOKS);
static ZZ_REQUEST: Stock = Stock::new("zz_request.gd", MESSAGE_HOOKS);

pub(crate) fn arena(message: &Gd<Object>, mask: u32) -> Option<(&'static str, i64, i64)> {
    for (stock, name, limit, width) in [
        (&WIPEOUT, "wo.event", 4096, 5),
        (&WIPEOUT_REQUEST, "wo.request", 256, 4),
        (&EVENT, "arena.event", 1 << 20, 5),
        (&REQUEST, "arena.request", 2048, 5),
        (&AIRDRIFT_EVENT, "g2g.event", 16384, 5),
        (&AIRDRIFT_REQUEST, "g2g.request", 2048, 4),
        (&HUNGRY_EVENT, "hungry.event", 8192, 5),
        (&HUNGRY_REQUEST, "hungry.request", 1024, 4),
        (&TPL_REQUEST, "tpl.request", 2048, 4),
        (&TPL_EVENT, "tpl.event", 2048, 4),
        (&LM_EVENT, "lookatme.event", 60000, 5),
        (&LM_REQUEST, "lookatme.request", 2048, 4),
        (&MM_EVENT, "mm.event", 65536 + 16 + 8, 5),
        (&MM_REQUEST, "mm.request", 256, 4),
        (&HS_EVENT, "hs.event", 65536 + 16 + 8, 5),
        (&HS_REQUEST, "hs.request", 256, 4),
        (&DD_EVENT, "delivery.event", 140000, 5),
        (&DD_REQUEST, "delivery.request", 2048, 4),
        (&DR_EVENT, "dr.event", 65536 + 16 + 8, 5),
        (&DR_REQUEST, "dr.request", 256, 4),
        (&PH_EVENT, "ph.event", 65536 + 16 + 8, 5),
        (&PH_REQUEST, "ph.request", 256, 4),
        (&PG_EVENT, "pg.event", 16384, 5),
        (&PG_REQUEST, "pg.request", 2048, 5),
        (&BFH_EVENT, "bfh.event", 4096, 5),
        (&BFH_REQUEST, "bfh.request", 256, 4),
        (&SC_EVENT, "sc.event", 4096, 5),
        (&SC_REQUEST, "sc.request", 256, 4),
        (&ZZ_EVENT, "zz.event", 65536 + 16 + 8, 7),
        (&ZZ_REQUEST, "zz.request", 256, 4),
    ] {
        if stock.extends(message) && stock.own(message) & mask == 0 {
            return Some((name, limit, width));
        }
    }
    None
}

pub(crate) fn stock_name(message: &Gd<Object>) -> Option<Variant> {
    arena(message, 3)
        .map(|(kind, _, _)| name(kind))
        .or_else(|| crate::gs_net::game_wire::stock_name(message).map(name))
}

pub(crate) fn validation(
    message: &Gd<Object>,
    result: &mut Gd<Object>,
    public: bool,
) -> Option<Variant> {
    let (name, _, _) = arena(message, if public { 192 } else { 64 })?;
    let code = whole(message, "kind");
    if code >= 0 && code < whole(message, "_kind_limit") {
        return Some(success(result, &true.to_variant()));
    }
    let why = if name == "tpl.request" {
        format!("Unknown ask {code}.")
    } else if name.ends_with(".request") {
        format!("Unknown request kind {code}.")
    } else {
        format!("Unknown event kind {code}.")
    };
    Some(fail(result, &"invalid".to_variant(), &why))
}
pub(crate) fn write_arena(message: &Gd<Object>, writer: &mut GSSimNetWriter, width: i64) {
    let bytes = message.get("body").to::<PackedByteArray>();
    writer.bits.write_bits(whole(message, "kind"), width);
    writer.bits.write_bytes(bytes.as_slice());
}

pub(crate) fn read_arena(
    message: &mut Gd<Object>,
    reader: &mut gs_sim_snapshot::Reader,
    limit: i64,
    width: i64,
) {
    message.set("kind", &reader.read_bits(width).to_variant());
    message.set(
        "body",
        &PackedByteArray::from(reader.read_bytes(limit)).to_variant(),
    );
}

/// Send a stock game's body without first allocating a message and writer object.
pub(crate) fn send_body(
    net: &mut Gd<Object>,
    factory: &mut Gd<Object>,
    name: &str,
    peer: i64,
    kind: i64,
    body: &PackedByteArray,
    width: i64,
) {
    static SEND: Stock = Stock::new("gs_net_manager.gd", &["send"]);
    let Some(mut registry) = object(net, "messages") else {
        return;
    };
    let key = StringName::from(name).to_variant();
    let id = crate::net_glue::id_in(&mut registry, &key);
    if id < 0 {
        return;
    }
    let declared = entry(&registry.get("_by_name"), &key);
    if !SEND.extends(net)
        || SEND.own(net) != 0
        || REGISTRY.own(&registry) & 1 != 0
        || field(&declared, "script") != factory.to_variant()
    {
        let message = factory.call("new", &[kind.to_variant(), body.to_variant()]);
        net.call("send", &[message, peer.to_variant()]);
        return;
    }
    let (Some(mut stats), Some(mut probe)) = (object(net, "stats"), object(net, "_packet_probe"))
    else {
        return;
    };
    let callback = net.get("send_fn");
    if !callback.call("is_valid", &[]).booleanize() {
        return;
    }
    let mut inner = gs_sim_snapshot::Writer::new();
    inner.write_bits(kind, width);
    inner.write_bytes(body.as_slice());
    if inner.overflowed {
        return;
    }
    let mut packet = gs_sim_snapshot::Writer::new();
    packet.write_bits(id, ID_BITS);
    packet.write_varint(inner.bit_pos as i64);
    packet.align();
    packet.append_aligned(&inner.bytes);
    let payload = PackedByteArray::from(packet.bytes);
    let size = payload.len() as i64;
    crate::gs_net::game_io::deliver(&callback, peer, payload, int(&field(&declared, "delivery")));
    sent(&mut stats, size, 1, 1);
    note_probe(&mut probe, &key, true, size);
}

pub(crate) fn encode_body(
    message: &Gd<Object>,
    writer_type: &mut Gd<Object>,
) -> Option<Gd<Object>> {
    if let Some((_, _, width)) = arena(message, 12) {
        let mut writer = GSSimNetWriter::new_gd();
        write_arena(message, &mut writer.bind_mut(), width);
        return Some(writer.upcast());
    }
    if crate::gs_net::game_wire::stock_name(message).is_some() {
        let mut writer = GSSimNetWriter::new_gd();
        if crate::gs_net::game_wire::write(message, &mut writer.bind_mut().bits, true) {
            return Some(writer.upcast());
        }
    }
    let body = writer_type.call("new", &[]).try_to::<Gd<Object>>().ok()?;
    static MESSAGE: Stock = Stock::new("gs_net_message.gd", &["write"]);
    if MESSAGE.extends(message) && MESSAGE.own(message) == 0 {
        message.clone().call("_write", vslice![body]);
    } else {
        message.clone().call("write", vslice![body]);
    }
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

/// Whether the probe's script is the stock `GSProfilerNetCost`, whose count is gs-sim's own.
fn counts_natively(script: &Gd<Object>) -> bool {
    script
        .get("resource_path")
        .stringify()
        .to_string()
        .ends_with("/gs_profiler_net_cost.gd")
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
    if let Ok(class) = class.try_to_relaxed::<StringName>()
        && object(probe, "_script").is_some_and(|script| counts_natively(&script))
    {
        crate::port_gs_profiler::tally::packet(&class, out, bytes);
        return;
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
        crate::calls::hit("GSSimNetPackets.write_body");
        let width = arena(&message, 0).map_or(5, |(_, _, width)| width);
        write_arena(&message, &mut writer.bind_mut(), width);
    }

    #[func]
    fn read_body(&self, mut message: Gd<Object>, mut reader: Gd<GSSimNetReader>, limit: i64) {
        crate::calls::hit("GSSimNetPackets.read_body");
        let width = arena(&message, 0).map_or(5, |(_, _, width)| width);
        reader
            .bind_mut()
            .cursor(|r| read_arena(&mut message, r, limit, width));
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
            messages.call("decode", vslice![reader, from, server])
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
            GSSimNetGlue::default().encode(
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
        crate::gs_net::game_io::deliver(&send, peer, payload, crate::net_glue::int(&delivery));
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
        crate::gs_net::schema::ensure_sealed(&mut registry);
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
            let adopted = if crate::gs_net::schema::custom(&registry) {
                let Some(body) = body_reader(&registry, &body, bits) else {
                    return fail(&mut result, &parse, "No reader for the peer schema.");
                };
                registry.call(
                    "adopt_peer_schema",
                    &[peer, body.to_variant(), server.to_variant()],
                )
            } else {
                let mut reader = gs_sim_snapshot::Reader::at(body.as_slice(), 0, bits);
                crate::gs_net::schema::adopt(&mut registry, from, &mut reader, server)
            };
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
                if REGISTRY.own(&registry) & 16 != 0 {
                    registry.call("_note_skipped", &[peer, id, bits.to_variant()]);
                } else {
                    skipped(&registry, peer, id, bits);
                }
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
        if let Some((_, limit, width)) = arena(&obj, 48) {
            read_arena(
                &mut obj,
                &mut gs_sim_snapshot::Reader::at(body.as_slice(), 0, bits),
                limit,
                width,
            );
        } else if !crate::gs_net::game_wire::read(
            &mut obj,
            &mut gs_sim_snapshot::Reader::at(body.as_slice(), 0, bits),
            true,
        ) {
            let Some(body) = body_reader(&registry, &body, bits) else {
                return fail(&mut result, &parse, "No reader for the message.");
            };
            static MESSAGE: Stock = Stock::new("gs_net_message.gd", &["read"]);
            if MESSAGE.extends(&obj) && MESSAGE.own(&obj) == 0 {
                obj.call("_read", vslice![body]);
            } else {
                obj.call("read", vslice![body]);
            }
        }
        // A short body may come from an older sender. Validate the message as it stands.
        if let Some(valid) = validation(&obj, &mut result, true) {
            if !field(&valid, "ok").booleanize() {
                let said = format!("Message '{kind}' failed validation.");
                return valid.call("wrap", &[said.to_variant()]);
            }
        } else {
            static MESSAGE: Stock = Stock::new("gs_net_message.gd", &["_validate", "validate"]);
            let valid =
                crate::gs_net::game_wire::validate(&obj, &mut result).unwrap_or_else(|| {
                    if MESSAGE.extends(&obj) && MESSAGE.own(&obj) == 0 {
                        success(&mut result, &true.to_variant())
                    } else if MESSAGE.own(&obj) & 2 == 0 {
                        obj.call("_validate", &[])
                    } else {
                        obj.call("validate", &[])
                    }
                });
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
            #[cfg(all(
                feature = "net_core",
                feature = "net_bits",
                feature = "snapshot",
                feature = "coin_grab"
            ))]
            if crate::gs_net::template::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(
                feature = "course",
                feature = "hazards",
                feature = "snapshot",
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "net_pack",
                feature = "weapon_net",
                feature = "net_bits"
            ))]
            if crate::wipeout::net::events::dispatch(&handler, &message) {
                return;
            }
            if crate::gs_net::profile::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "net_core", feature = "net_bits"))]
            if crate::delivery::net::dispatch(&handler, &message) {
                return;
            }
            #[cfg(feature = "present")]
            if crate::fatal_contact::event_wire::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "witches", feature = "net_bits"))]
            if crate::lm_port::net::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(feature = "net_bits")]
            if crate::zz_ticks::net::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(
                feature = "brain",
                feature = "doors",
                feature = "crowd",
                feature = "net_bits"
            ))]
            if crate::murder::net::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(
                feature = "deathrun",
                feature = "doors",
                feature = "crowd",
                feature = "net_bits"
            ))]
            if crate::hide_seek_port::net::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(
                feature = "deathrun",
                feature = "net_bits",
                feature = "motor",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if crate::deathrun_port::net::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
            if crate::gs_net::prop_hunt::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "playlot", feature = "net_bits"))]
            if crate::gs_net::playlot::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
            if crate::gs_net::hungry::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "airdrift", feature = "net_bits"))]
            if crate::gs_net::airdrift::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(feature = "airdrift", feature = "net_bits"))]
            if crate::gs_net::airdrift::requests::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if crate::buses_port::net::events::dispatch(&handler, &message) {
                return;
            }
            #[cfg(all(
                feature = "brain",
                feature = "decks",
                feature = "motor",
                feature = "volumes",
                feature = "players",
                feature = "weapon",
                feature = "killview",
                feature = "events",
                feature = "present",
                feature = "hull_view",
                feature = "rank",
                feature = "doors",
                feature = "crowd",
                feature = "net_core",
                feature = "net_bits",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net",
                feature = "interp"
            ))]
            if crate::smash::net::events::dispatch(&handler, &message) {
                return;
            }
            if crate::gs_net::game_runtime::layers::dispatch(&handler, &message)
                || crate::gs_net::game_runtime::workbench::dispatch(&handler, &message)
            {
                return;
            }
            if crate::gs_net::game_runtime::avatar::dispatch(&handler, &message) {
                return;
            }
            handler.call(&[message]);
        } else if !has(&registry.get("_warned_missing"), &kind) {
            if REGISTRY.own(&registry) & 32 != 0 {
                registry.call("_warn_missing", &[kind]);
            } else {
                missing(&registry, kind);
            }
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
        return manager.call("receive", vslice![payload, from]);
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

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetMessageRegistry {}

fn skipped(registry: &Gd<Object>, peer: Variant, id: Variant, bits: i64) {
    let peers = registry.get("_skipped_noted");
    let noted = peers.call(
        "get_or_add",
        &[peer.clone(), VarDictionary::new().to_variant()],
    );
    if crate::net_glue::len(&noted) >= 64 || has(&noted, &id) {
        return;
    }
    noted.call("set", &[id.clone(), true.to_variant()]);
    if let Some(mut log) = object(registry, "_registry_log") {
        let mut detail = VarDictionary::new();
        detail.set("peer", &peer);
        detail.set("id", &id);
        detail.set("bits", bits);
        log.call(
            "debug",
            vslice![
                "net.msg",
                "skipped a message type this end does not have",
                detail
            ],
        );
    }
}

fn missing(registry: &Gd<Object>, kind: Variant) {
    registry
        .get("_warned_missing")
        .call("set", &[kind.clone(), true.to_variant()]);
    if let Some(mut log) = object(registry, "_registry_log") {
        let mut detail = VarDictionary::new();
        detail.set("type", &kind.to_string().to_variant());
        log.call(
            "warn",
            vslice!["net.msg", "no handler for message type", detail],
        );
    }
}

#[godot_api]
impl GSSimNetMessageRegistry {
    #[func(gd_self)]
    fn knows_peer(this: Gd<Self>, peer_id: i64) -> bool {
        has(
            &this.upcast::<Object>().get("_peers"),
            &peer_id.to_variant(),
        )
    }

    #[func(gd_self)]
    fn peer_has(this: Gd<Self>, peer_id: i64, type_name: StringName) -> bool {
        let row = entry(
            &this.upcast::<Object>().get("_peers"),
            &peer_id.to_variant(),
        );
        row.is_nil()
            || has(
                &field(&row, "names"),
                &GString::from(&type_name).to_variant(),
            )
    }

    #[func(gd_self)]
    fn peer_supports(this: Gd<Self>, peer_id: i64, feature: i64) -> bool {
        crate::net_tables::peer_supports(&this.upcast(), &peer_id.to_variant(), feature)
    }

    #[func(gd_self)]
    fn is_refused(this: Gd<Self>, peer_id: i64) -> bool {
        has(
            &this.upcast::<Object>().get("_refused"),
            &peer_id.to_variant(),
        )
    }

    #[func(gd_self)]
    fn id_of(this: Gd<Self>, type_name: StringName) -> i64 {
        crate::net_glue::id_in(&mut this.upcast(), &type_name.to_variant())
    }

    #[func(gd_self)]
    fn delivery_of(this: Gd<Self>, type_name: StringName) -> i64 {
        let known = entry(
            &this.upcast::<Object>().get("_by_name"),
            &type_name.to_variant(),
        );
        if known.is_nil() {
            RELIABLE
        } else {
            int(&field(&known, "delivery"))
        }
    }

    #[func(gd_self)]
    fn count(this: Gd<Self>) -> i64 {
        crate::net_glue::len(&this.upcast::<Object>().get("_by_name"))
    }

    #[func(gd_self)]
    fn encode(this: Gd<Self>, message: Gd<Object>, writer: Gd<Object>) -> Variant {
        let registry = this.upcast::<Object>();
        let (Some(factory), Some(result)) = (
            object(&registry, "_registry_writer"),
            object(&registry, "_registry_result"),
        ) else {
            return Variant::nil();
        };
        GSSimNetGlue::default().encode(
            registry,
            message,
            writer,
            factory,
            result,
            "invalid".to_variant(),
        )
    }

    #[func(gd_self)]
    fn decode(this: Gd<Self>, reader: Gd<Object>, from_peer_id: i64, is_server: bool) -> Variant {
        let registry = this.upcast::<Object>();
        let Some(result) = object(&registry, "_registry_result") else {
            return Variant::nil();
        };
        GSSimNetPackets {}.decode(registry, reader, from_peer_id, is_server, result)
    }

    #[func(gd_self)]
    fn dispatch(this: Gd<Self>, message: Variant) {
        GSSimNetPackets {}.dispatch(this.upcast(), message);
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimNetStats {}

#[godot_api]
impl GSSimNetStats {
    #[func(gd_self)]
    fn note_sent(this: Gd<Self>, bytes: i64, #[opt(default = 1)] message_count: i64) {
        sent(&mut this.upcast(), bytes, 1, message_count);
    }

    #[func(gd_self)]
    fn note_sent_many(this: Gd<Self>, bytes: i64, packets: i64, message_count: i64) {
        sent(&mut this.upcast(), bytes, packets, message_count);
    }

    #[func(gd_self)]
    fn note_received(this: Gd<Self>, bytes: i64, #[opt(default = 1)] message_count: i64) {
        received(&mut this.upcast(), bytes, message_count);
    }

    #[func(gd_self)]
    fn note_decode_failure(this: Gd<Self>) {
        add(&mut this.upcast(), "decode_failures", 1);
    }

    #[func(gd_self)]
    fn note_direction_violation(this: Gd<Self>) {
        add(&mut this.upcast(), "direction_violations", 1);
    }

    #[func(gd_self)]
    fn note_rate_limited(this: Gd<Self>) {
        add(&mut this.upcast(), "rate_limited", 1);
    }

    #[func(gd_self)]
    fn note_rtt(this: Gd<Self>, rtt_ms: f64) {
        net_say::note_rtt(&this.upcast(), rtt_ms);
    }

    #[func(gd_self)]
    fn note_snapshot(this: Gd<Self>, tick: i64) {
        net_say::note_snapshot(&mut this.upcast(), tick);
    }

    #[func(gd_self)]
    fn roll(this: Gd<Self>) {
        roll(&mut this.upcast());
    }

    #[func(gd_self)]
    fn rtt_percentile(this: Gd<Self>, #[opt(default = 0.5)] percentile: f64) -> f64 {
        net_say::rtt_percentile(&this.upcast(), percentile)
    }

    #[func(gd_self)]
    fn loss_rate(this: Gd<Self>) -> f64 {
        let stats = this.upcast::<Object>();
        let lost = whole(&stats, "snapshots_lost");
        let expected = lost + whole(&stats, "snapshots_received");
        if expected <= 0 {
            0.0
        } else {
            lost as f64 / expected as f64
        }
    }

    #[func(gd_self)]
    fn average_packet_bytes(this: Gd<Self>) -> f64 {
        let stats = this.upcast::<Object>();
        let packets = whole(&stats, "packets_sent");
        if packets == 0 {
            0.0
        } else {
            whole(&stats, "bytes_sent") as f64 / packets as f64
        }
    }
}
